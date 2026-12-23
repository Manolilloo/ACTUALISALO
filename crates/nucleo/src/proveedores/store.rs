//! Microsoft Store por su herramienta oficial, `store updates --format jsonl`, aún en Preview.

use super::*;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

/// Los únicos argumentos que se usan. `--apply` instalaría: no debe aparecer nunca aquí.
pub const ARGUMENTOS: [&str; 3] = ["updates", "--format", "jsonl"];
const SIN_VENTANA: u32 = 0x0800_0000;
const MAXIMO: u64 = 8 << 20;

pub struct Store {
    ejecutable: PathBuf,
    capturas: PathBuf,
}

impl Store {
    pub fn new(carpeta_datos: PathBuf) -> Self {
        Self { ejecutable: ejecutable(), capturas: carpeta_datos }
    }
    /// Para pruebas: otro ejecutable en lugar del real.
    pub fn con_ejecutable(ejecutable: PathBuf, capturas: PathBuf) -> Self {
        Self { ejecutable, capturas }
    }
}

#[derive(Debug, PartialEq)]
pub enum Lectura {
    /// Las novedades y los nombres de lo que la Store ve, pero no gestiona.
    Completa(Vec<Novedad>, Vec<String>),
    NoReconocida,
}

/// La Store no dice qué versión ofrece: solo la que hay.
#[derive(Debug, PartialEq)]
pub struct Novedad {
    /// Nombre de familia del paquete, que también sirve para actualizarlo.
    pub familia: String,
    pub nombre: String,
    pub fabricante: Option<String>,
    pub version: Option<String>,
}

impl Proveedor for Store {
    fn ficha(&self) -> Ficha {
        Ficha {
            id: "store",
            nombre: "Microsoft Store",
            detecta: true,
            descarga: true,
            instala: true,
            elige_canal: false,
            abre_app: Some(Destino::Store),
            requiere_admin_para_buscar: false,
            limite: Duration::from_secs(60),
        }
    }

    fn le_corresponde(&self, i: &Instalado) -> bool {
        i.gestor == Gestor::Store
    }

    fn consultar(&self, inventario: &[Instalado], cancelar: &Cancelacion) -> Result<Respuesta, Fallo> {
        let salida = self.ejecutar(cancelar)?;
        let Lectura::Completa(novedades, ajenas) = interpretar(&salida) else {
            // Se guarda, solo en este equipo, para poder ver qué ha cambiado.
            let _ = std::fs::write(self.capturas.join("store-respuesta.jsonl"), &salida);
            return Err(Aviso::new("store_no_reconocida").into());
        };
        let con_novedad = |i: &Instalado| i.familia.as_ref().is_some_and(|f| novedades.iter().any(|n| n.familia.eq_ignore_ascii_case(f)));
        Ok(Respuesta {
            comprobados: inventario.iter().filter(|i| self.le_corresponde(i) && !con_novedad(i)).map(|i| i.clave.clone()).collect(),
            candidatos: novedades.iter().map(candidato).collect(),
            avisos: (!ajenas.is_empty()).then(|| Aviso::con("store_ajenas", ajenas.join(", "))).into_iter().collect(),
            ..Default::default()
        })
    }
}

fn candidato(n: &Novedad) -> Candidato {
    Candidato {
        id: n.familia.clone(),
        nombre: n.nombre.clone(),
        fabricante: n.fabricante.clone(),
        clave_instalado: None,
        codigos: vec![],
        familias: vec![n.familia.to_lowercase()],
        version_instalada: n.version.clone(),
        version_disponible: None,
        ofrecida: true,
        decide_el_proveedor: true,
        tipo: Tipo::Programa,
        categoria: Categoria::Recomendada,
        salto_de_rama: false,
        accion: Accion::Actualizar,
        ancla: None,
        avisos: vec![],
        detalle: Detalle { metodo: Some("store".into()), compatible: Some(true), requiere_admin: Some(false), requiere_reinicio: Some(false), requiere_cerrar: Some(true), ..Default::default() },
    }
}

impl Store {
    fn ejecutar(&self, cancelar: &Cancelacion) -> Result<String, Fallo> {
        // El alias es un enlace especial: `exists()` no lo puede seguir, `symlink_metadata` sí lo ve.
        if std::fs::symlink_metadata(&self.ejecutable).is_err() {
            return Err(Aviso::new("store_ausente").into());
        }
        let mut hijo = Command::new(&self.ejecutable)
            .args(ARGUMENTOS)
            .creation_flags(SIN_VENTANA)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Aviso::con("store_no_arranca", e.raw_os_error().unwrap_or(0).to_string()))?;
        let tubo = hijo.stdout.take().expect("salida redirigida");
        let lector = std::thread::spawn(move || {
            let mut b = vec![];
            tubo.take(MAXIMO).read_to_end(&mut b).map(|_| b)
        });
        let codigo = loop {
            if cancelar.cancelado() {
                // Es nuestro proceso y solo consulta: se puede cerrar sin riesgo.
                let _ = hijo.kill();
                let _ = hijo.wait();
                return Err(Aviso::new("cancelado").into());
            }
            match hijo.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => return Err(Aviso::new("store_no_reconocida").into()),
            }
        };
        let bytes = lector.join().ok().and_then(|r| r.ok()).unwrap_or_default();
        if !codigo.success() {
            return Err(Aviso::con("store_error", codigo.code().unwrap_or(-1).to_string()).into());
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Solo da por bueno lo observado: una línea `item` por novedad y al final una `completed`, esquema 1,
/// `succeeded`, completa y con la misma cuenta. Ante cualquier otra cosa, no reconocida.
pub fn interpretar(salida: &str) -> Lectura {
    leer(salida).map_or(Lectura::NoReconocida, |(v, ajenas)| Lectura::Completa(v, ajenas))
}

fn leer(salida: &str) -> Option<(Vec<Novedad>, Vec<String>)> {
    let lineas = salida.trim_start_matches('\u{feff}').lines().filter(|l| !l.trim().is_empty());
    let todas = lineas.map(serde_json::from_str).collect::<Result<Vec<serde_json::Value>, _>>().ok()?;
    if !todas.iter().all(|v| v["schemaVersion"] == 1 && v["command"] == "updates") {
        return None;
    }
    let (fin, items) = todas.split_last()?;
    let d = &fin["data"];
    if fin["type"] != "completed" || d["status"] != "succeeded" || d["partial"] != false || d["count"].as_u64()? != items.len() as u64 {
        return None;
    }
    let (ajenos, propios): (Vec<_>, Vec<_>) = items.iter().partition(|v| v["data"]["status"] == "ExternalUpdateAvailable");
    Some((propios.into_iter().map(novedad).collect::<Option<_>>()?, ajenos.into_iter().map(ajena).collect::<Option<_>>()?))
}

/// Un programa con su propio instalador que también está en la Store, como PowerToys. No lo gestiona ella:
/// se cuenta y se deja a las demás fuentes.
fn ajena(v: &serde_json::Value) -> Option<String> {
    let d = &v["data"];
    let id = d["packageId"].as_str().filter(|t| t.len() >= 9 && t.bytes().all(|b| b.is_ascii_alphanumeric()))?;
    (v["type"] == "item").then(|| d["displayName"].as_str().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(id).to_string())
}

fn novedad(v: &serde_json::Value) -> Option<Novedad> {
    let d = &v["data"];
    let texto = |c: &str| d[c].as_str().map(str::trim).filter(|t| !t.is_empty()).map(String::from);
    if v["type"] != "item" || d["status"] != "StoreUpdateAvailable" {
        return None;
    }
    let familia = texto("packageId").filter(|f| familia_valida(f))?;
    Some(Novedad { nombre: texto("displayName").unwrap_or_else(|| familia.clone()), fabricante: texto("publisher"), version: texto("version"), familia })
}

/// `Nombre.Del.Paquete_8wekyb3d8bbwe`. Se usará como argumento, así que no puede ser otra cosa.
pub fn familia_valida(t: &str) -> bool {
    let Some((nombre, editor)) = t.split_once('_') else { return false };
    (3..=50).contains(&nombre.len())
        && nombre.starts_with(|c: char| c.is_ascii_alphanumeric())
        && nombre.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && editor.len() == 13
        && editor.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// El alias de la propia Store, no el primer `store.exe` que aparezca en el PATH.
pub fn ejecutable() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Microsoft\WindowsApps\store.exe")
}
