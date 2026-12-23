//! Búsquedas completas con proveedores simulados: fallos, lentitud, cancelación y caché.

mod comun;
use comun::*;
use nucleo::datos::Datos;
use nucleo::inventario::Inventario;
use nucleo::modelo::*;
use nucleo::motor::{ultimo, Busqueda};
use nucleo::proveedores::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Funcion = Box<dyn Fn(&Cancelacion) -> Result<Respuesta, Fallo> + Send + Sync>;

struct Simulado {
    id: &'static str,
    limite: Duration,
    veces: AtomicUsize,
    hacer: Funcion,
}

impl Proveedor for Simulado {
    fn ficha(&self) -> Ficha {
        Ficha {
            id: self.id,
            nombre: self.id,
            detecta: true,
            descarga: false,
            instala: false,
            elige_canal: false,
            abre_app: None,
            requiere_admin_para_buscar: false,
            limite: self.limite,
        }
    }
    fn le_corresponde(&self, i: &Instalado) -> bool {
        (self.id == "store") == (i.gestor == Gestor::Store)
    }
    fn consultar(&self, _: &[Instalado], c: &Cancelacion) -> Result<Respuesta, Fallo> {
        self.veces.fetch_add(1, Ordering::SeqCst);
        (self.hacer)(c)
    }
}

fn simulado(id: &'static str, limite_ms: u64, hacer: impl Fn(&Cancelacion) -> Result<Respuesta, Fallo> + Send + Sync + 'static) -> Arc<Simulado> {
    Arc::new(Simulado { id, limite: Duration::from_millis(limite_ms), veces: AtomicUsize::new(0), hacer: Box::new(hacer) })
}

fn winget_bueno() -> Arc<Simulado> {
    simulado("winget", 5000, |_| Ok(Respuesta { candidatos: vec![candidato("X.App", "a", "1.0", "1.1", true)], ..Default::default() }))
}

fn buscar(proveedores: Vec<Arc<dyn Proveedor>>, datos: Option<&mut Datos>, forzar: bool, cancelar: Cancelacion, emitir: &mut dyn FnMut(&Resultado)) -> Resultado {
    let elementos = vec![programa("a", "App", "1.0", ""), appx("tienda_1", "De la Store", "1.0", Gestor::Store)];
    let inventariar = Box::new(move |_: &_| Inventario { elementos, ..Default::default() });
    Busqueda { proveedores, inventariar, solo: None, forzar, cancelar }.ejecutar(datos, emitir)
}

fn estado<'a>(r: &'a Resultado, id: &str) -> &'a EstadoProveedor {
    &r.proveedores.iter().find(|p| p.id == id).unwrap().estado
}

#[test]
fn un_fallo_no_afecta_al_resto() {
    let r = buscar(
        vec![
            winget_bueno(),
            simulado("sin-red", 5000, |_| Err(Aviso::new("sin_red").into())),
            simulado("revienta", 5000, |_| panic!("a propósito")),
            simulado("lento", 200, |_| {
                std::thread::sleep(Duration::from_secs(20));
                Ok(Respuesta::default())
            }),
            simulado("no-aplica", 5000, |_| Err(Fallo::NoAplica)),
        ],
        None,
        false,
        Cancelacion::default(),
        &mut |_| {},
    );
    assert_eq!(r.estado, EstadoBusqueda::Completa);
    assert!(r.filas.len() == 1 && r.filas[0].marcada);
    assert!(matches!(estado(&r, "sin-red"), EstadoProveedor::Fallido { motivo } if motivo.codigo == "sin_red"));
    assert!(matches!(estado(&r, "revienta"), EstadoProveedor::Fallido { motivo } if motivo.codigo == "fallo_interno"));
    assert_eq!(*estado(&r, "lento"), EstadoProveedor::TiempoAgotado);
    assert_eq!(*estado(&r, "no-aplica"), EstadoProveedor::NoAplica);
    assert_eq!(r.cobertura.fallos, ["sin-red", "revienta", "lento"]);
    assert!(!r.todo_al_dia());
}

#[test]
fn sin_red_termina_y_lo_dice() {
    let caido = |id| simulado(id, 5000, |_| Err(Aviso::new("sin_red").into()));
    let r = buscar(vec![caido("winget"), caido("store")], None, false, Cancelacion::default(), &mut |_| {});
    assert_eq!((r.cobertura.sin_comprobar, r.cobertura.comprobados, r.filas.len()), (2, 0, 0));
}

#[test]
fn los_resultados_llegan_segun_responden() {
    let lento = simulado("store", 5000, |_| {
        std::thread::sleep(Duration::from_millis(400));
        Ok(Respuesta::default())
    });
    let mut vistos = vec![];
    buscar(vec![winget_bueno(), lento], None, false, Cancelacion::default(), &mut |r| {
        vistos.push((r.estado, r.filas.len(), estado(r, "store").clone()));
    });
    assert!(vistos.contains(&(EstadoBusqueda::EnCurso, 1, EstadoProveedor::Pendiente)), "{vistos:?}");
    assert_eq!(vistos.last().unwrap().0, EstadoBusqueda::Completa);
}

#[test]
fn cancelar_es_rapido_y_no_pisa_lo_guardado() {
    let t = Temporal::new("cancelar");
    let mut d = Datos::abrir(&t.0).unwrap();
    buscar(vec![winget_bueno()], Some(&mut d), false, Cancelacion::default(), &mut |_| {});
    let c = Cancelacion::default();
    let boton = c.clone();
    // Un proveedor que ni siquiera atiende a la cancelación.
    let sordo = simulado("store", 60_000, move |_| {
        boton.cancelar();
        std::thread::sleep(Duration::from_secs(20));
        Ok(Respuesta::default())
    });
    let inicio = Instant::now();
    let r = buscar(vec![sordo], Some(&mut d), true, c, &mut |_| {});
    assert!(inicio.elapsed() < Duration::from_secs(1));
    assert_eq!((r.estado, estado(&r, "store")), (EstadoBusqueda::Cancelada, &EstadoProveedor::Cancelado));
    let guardado = ultimo(&d).unwrap();
    assert_eq!((guardado.estado, guardado.filas.len()), (EstadoBusqueda::Completa, 1));
}

#[test]
fn reutiliza_lo_reciente_salvo_que_se_fuerce() {
    let t = Temporal::new("reutilizar");
    let mut d = Datos::abrir(&t.0).unwrap();
    let (w, malo) = (winget_bueno(), simulado("store", 5000, |_| Err(Aviso::new("sin_red").into())));
    let lista = || -> Vec<Arc<dyn Proveedor>> { vec![w.clone(), malo.clone()] };
    buscar(lista(), Some(&mut d), false, Cancelacion::default(), &mut |_| {});
    let r = buscar(lista(), Some(&mut d), false, Cancelacion::default(), &mut |_| {});
    assert!(matches!(estado(&r, "winget"), EstadoProveedor::Correcto { reutilizado: true, .. }));
    assert_eq!(r.filas.len(), 1);
    // Los fallos no se reutilizan.
    assert_eq!((w.veces.load(Ordering::SeqCst), malo.veces.load(Ordering::SeqCst)), (1, 2));
    buscar(lista(), Some(&mut d), true, Cancelacion::default(), &mut |_| {});
    assert_eq!(w.veces.load(Ordering::SeqCst), 2);
}

#[test]
fn la_base_danada_no_impide_abrir() {
    let t = Temporal::new("danada");
    std::fs::write(t.0.join("datos.db"), "x".repeat(4096)).unwrap();
    let mut d = Datos::abrir(&t.0).unwrap();
    assert!(ultimo(&d).is_none());
    buscar(vec![winget_bueno()], Some(&mut d), false, Cancelacion::default(), &mut |_| {});
    assert!(ultimo(&d).is_some());
    // La dañada se aparta, no se borra.
    let apartadas = std::fs::read_dir(&t.0).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("datos-danada"));
    assert_eq!(apartadas.count(), 1);
}

#[test]
fn preferencias_y_politicas_se_guardan() {
    use nucleo::politicas::*;
    let t = Temporal::new("ajustes");
    // Los ajustes guardados por una versión anterior, sin los de la ventana, se leen igual.
    let viejos: Ajustes = serde_json::from_str(r#"{"nvidia":"studio","espera_dias":3}"#).unwrap();
    assert_eq!((viejos.espera_dias, viejos.ventana), (3, Preferencias::default()));
    let d = Datos::abrir(&t.0).unwrap();
    let a = Ajustes { nvidia: TipoNvidia::Studio, espera_dias: 3, portables: r"D:\Portables".into(), ..Default::default() };
    d.guardar_ajustes(&a).unwrap();
    d.guardar_politica("winget:X", &Politica { excluida: true, ..Default::default() }).unwrap();
    drop(d);
    let d = Datos::abrir(&t.0).unwrap();
    assert_eq!((d.ajustes(), d.politicas().len()), (a, 1));
    d.guardar_politica("winget:X", &Politica::default()).unwrap();
    assert!(d.politicas().is_empty());
}
