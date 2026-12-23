//! Línea de comandos de ACTUALISALO. Toda la salida es JSON en UTF-8.

mod actualizar;

use nucleo::datos::{carpeta, Datos};
use nucleo::modelo::{Destino, EstadoBusqueda, Resultado};
use nucleo::motor::{ultimo, Busqueda};
use nucleo::politicas::TipoNvidia;
use nucleo::proveedores::Cancelacion;
use nucleo::{textos, util};
use serde_json::{json, Value};
use std::process::ExitCode;
use std::sync::OnceLock;

const AYUDA: &str = include_str!("ayuda.txt");
static CANCELAR: OnceLock<Cancelacion> = OnceLock::new();

/// Códigos de salida.
const BIEN: u8 = 0;
const ERROR: u8 = 1;
const ALGUN_PROVEEDOR_HA_FALLADO: u8 = 2;
const CANCELADA: u8 = 3;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match ejecutar(&args) {
        Ok((v, codigo)) => {
            if let Some(v) = v {
                println!("{}", serde_json::to_string_pretty(&v).unwrap());
            }
            codigo.into()
        }
        Err(e) => {
            println!("{}", json!({ "error": e }));
            ERROR.into()
        }
    }
}

type Salida = Result<(Option<Value>, u8), String>;

fn ejecutar(args: &[String]) -> Salida {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let abrir = || Datos::abrir(&carpeta()).map_err(|e| format!("base de datos: {e}"));
    let bien = |v: Value| Ok((Some(v), BIEN));
    match a[..] {
        [] | ["ayuda" | "--help" | "-h"] => {
            println!("{AYUDA}");
            Ok((None, BIEN))
        }
        ["--version"] => bien(json!({ "version": env!("CARGO_PKG_VERSION") })),
        ["buscar", ref opciones @ ..] => buscar(opciones, abrir()?),
        ["ultimo"] => bien(match ultimo(&abrir()?) {
            Some(r) => con_textos(&r),
            None => Value::Null,
        }),
        ["inventario", ref opciones @ ..] => {
            let todo = match opciones {
                [] => false,
                ["--todo"] => true,
                _ => return Err("opción desconocida".into()),
            };
            let i = nucleo::inventario::leer(&Default::default());
            let visibles: Vec<_> = i.elementos.iter().filter(|e| todo || e.oculto.is_none()).collect();
            bien(json!({ "resumen": nucleo::evaluacion::resumir(&i.elementos), "avisos": i.avisos, "elementos": visibles }))
        }
        ["proveedores"] => {
            let lista = nucleo::proveedores::todos(&Default::default(), carpeta());
            bien(json!(lista.iter().map(|p| p.ficha()).collect::<Vec<_>>()))
        }
        ["actualizar", ref opciones @ ..] => actualizar::actualizar(opciones, abrir()?),
        ["historial"] => actualizar::historial(&abrir()?, 20),
        ["historial", n] => actualizar::historial(&abrir()?, n.parse().map_err(|_| "número no válido")?),
        ["pendiente"] => actualizar::pendiente(&abrir()?),
        ["politica"] => bien(json!(abrir()?.politicas())),
        ["politica", id, ref cambio @ ..] => politica(&abrir()?, id, cambio),
        ["ajuste"] => bien(json!(abrir()?.ajustes())),
        ["ajuste", nombre, valor] => {
            let d = abrir()?;
            let mut x = d.ajustes();
            match (nombre, valor) {
                ("nvidia", "game_ready") => x.nvidia = TipoNvidia::GameReady,
                ("nvidia", "studio") => x.nvidia = TipoNvidia::Studio,
                ("espera_dias", n) => x.espera_dias = n.parse().ok().filter(|n| *n <= 365).ok_or("días no válidos (0 a 365)")?,
                ("portables", "ninguna") => x.portables = String::new(),
                ("portables", p) => {
                    nucleo::proveedores::portables::carpeta_valida(p).filter(|c| c.is_dir()).ok_or("tiene que ser una carpeta de este equipo, no un disco entero")?;
                    x.portables = p.into();
                }
                _ => return Err("ajuste o valor desconocido".into()),
            }
            d.guardar_ajustes(&x).map_err(|e| e.to_string())?;
            bien(json!(x))
        }
        ["abrir", que] => {
            let d = match que {
                "nvidia" => Destino::NvidiaApp,
                "store" => Destino::Store,
                "windows-update" => Destino::WindowsUpdate,
                "icue" => Destino::Icue,
                "razer" => Destino::RazerSynapse,
                "msi-center" => Destino::MsiCenter,
                _ => return Err("solo se puede abrir: nvidia, store, windows-update, icue, razer, msi-center".into()),
            };
            nucleo::abrir::abrir(d).map_err(|e| textos::aviso(&e))?;
            bien(json!({ "abierto": que }))
        }
        _ => Err("orden desconocida; prueba con «ayuda»".into()),
    }
}

fn buscar(opciones: &[&str], mut datos: Datos) -> Salida {
    let (mut forzar, mut eventos, mut solo) = (false, false, None);
    let mut o = opciones.iter();
    while let Some(x) = o.next() {
        match *x {
            "--forzar" => forzar = true,
            "--eventos" => eventos = true,
            "--solo" => solo = Some(o.next().ok_or("falta la lista de proveedores")?.split(',').collect::<Vec<_>>()),
            _ => return Err(format!("opción desconocida: {x}")),
        }
    }
    let cancelar = CANCELAR.get_or_init(Cancelacion::default).clone();
    let _ = unsafe { windows::Win32::System::Console::SetConsoleCtrlHandler(Some(al_pulsar_ctrl_c), true) };
    let mut b = Busqueda::normal(&datos, forzar, cancelar);
    if let Some(s) = &solo {
        if s.iter().any(|x| !b.proveedores.iter().any(|p| p.ficha().id == *x)) {
            return Err("proveedor desconocido; mira «proveedores»".into());
        }
        b.solo = Some(s.iter().map(|x| x.to_string()).collect());
    }
    let t = std::time::Instant::now();
    let mut emitir = |r: &Resultado| {
        if eventos && r.estado == EstadoBusqueda::EnCurso {
            let p: Vec<_> = r.proveedores.iter().map(textos::estado_proveedor).collect();
            println!("{}", json!({ "ms": t.elapsed().as_millis() as u64, "filas": r.filas.len(), "proveedores": p }));
        }
    };
    let r = b.ejecutar(Some(&mut datos), &mut emitir);
    let codigo = match r.estado {
        EstadoBusqueda::Cancelada => CANCELADA,
        _ if !r.cobertura.fallos.is_empty() => ALGUN_PROVEEDOR_HA_FALLADO,
        _ => BIEN,
    };
    Ok((Some(con_textos(&r)), codigo))
}

/// El resultado completo más los mismos textos que enseña la ventana.
fn con_textos(r: &Resultado) -> Value {
    let mut v = json!(r);
    v["textos"] = json!({
        "cobertura": textos::cobertura(r),
        "fecha": util::fecha_y_hora(r.fin.unwrap_or(r.inicio)),
        "proveedores": r.proveedores.iter().map(textos::estado_proveedor).collect::<Vec<_>>(),
        "todo_al_dia": r.todo_al_dia(),
    });
    v
}

fn politica(d: &Datos, id: &str, cambio: &[&str]) -> Salida {
    let mut p = d.politicas().remove(id).unwrap_or_default();
    match cambio {
        [] => {}
        ["excluir"] => p.excluida = true,
        ["posponer", dias] => {
            let n: i64 = dias.parse().ok().filter(|n| (1..=365).contains(n)).ok_or("días no válidos (1 a 365)")?;
            p.pospuesta_hasta = Some(util::ahora() + n * 86_400);
        }
        ["fijar", v] => match nucleo::version::leer(v.trim_end_matches(".*")) {
            nucleo::version::Lectura::Exacta(_) => p.fijada = Some(v.to_string()),
            _ => return Err("versión no válida".into()),
        },
        ["canal", "beta"] => p.acepta_beta = true,
        ["canal", "estable"] => p.acepta_beta = false,
        ["quitar"] => p = Default::default(),
        _ => return Err("cambio desconocido; prueba con «ayuda»".into()),
    }
    d.guardar_politica(id, &p).map_err(|e| e.to_string())?;
    Ok((Some(json!({ id: p })), BIEN))
}

unsafe extern "system" fn al_pulsar_ctrl_c(_: u32) -> windows::core::BOOL {
    if let Some(c) = CANCELAR.get() {
        c.cancelar();
    }
    true.into()
}
