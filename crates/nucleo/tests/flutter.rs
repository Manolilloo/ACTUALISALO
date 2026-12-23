//! Flutter de mentira: una carpeta temporal y respuestas preparadas.

mod comun;
use comun::*;
use nucleo::actualizar::ejecutor::{Lote, Ritmo};
use nucleo::actualizar::flutter::{Acciones, Flutter as Instala};
use nucleo::actualizar::*;
use nucleo::datos::Datos;
use nucleo::flutter::CLAVE;
use nucleo::modelo::*;
use nucleo::proveedores::flutter::{interpretar, Flutter};
use nucleo::proveedores::{Cancelacion, Fallo};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

const OFICIAL: &str = "https://github.com/flutter/flutter.git";

/// Revisión inventada, distinta para cada versión.
fn revision(version: &str) -> String {
    format!("{:0>40}", version.replace('.', "a"))
}

/// Con la forma de la lista real del 17-12-2026.
fn lista() -> String {
    let r = |v: &str, canal: &str| serde_json::json!({"hash": revision(v), "channel": canal, "version": v, "release_date": "2026-12-10T23:39:32.238176Z", "archive": "x", "sha256": "x"});
    serde_json::json!({
        "base_url": "https://storage.googleapis.com/flutter_infra_release/releases",
        "current_release": {"beta": revision("3.52.0-0.1.pre"), "stable": revision("3.50.3")},
        "releases": [r("3.52.0-0.1.pre", "beta"), r("3.50.3", "stable"), r("3.50.2", "stable"), r("3.47.9", "stable")]
    })
    .to_string()
}

struct Equipo(Temporal);

impl Equipo {
    fn new(nombre: &str, version: &str) -> Self {
        let e = Self(Temporal::new(&format!("flutter-{nombre}")));
        std::fs::create_dir_all(e.0 .0.join(r"sdk\bin\cache")).unwrap();
        e.ficha(version, "stable", OFICIAL);
        e
    }
    fn ficha(&self, version: &str, canal: &str, origen: &str) {
        escribir_ficha(&self.0 .0.join("sdk"), version, canal, origen);
    }
    fn buscar(&self, respuesta: Result<String, Aviso>) -> Resultado {
        let flutter = Instalado { clave: CLAVE.into(), origen: Origen::Herramienta, ambito: Ambito::Usuario, codigo: None, ..programa("x", "Flutter", "", "Google") };
        let inv = [flutter, programa("otra", "Otra", "1.0", "")];
        let p = Flutter { raiz: Some(self.0 .0.join("sdk")) };
        let suyo = match p.consultar_con(&inv, &|s, r| {
            assert_eq!((s, r), ("storage.googleapis.com", "/flutter_infra_release/releases/releases_windows.json"));
            respuesta.clone().map(String::into_bytes)
        }) {
            Ok(r) => parcial("flutter", bien(), Some(r), &[&inv[0]]),
            Err(Fallo::Error(motivo)) => parcial("flutter", EstadoProveedor::Fallido { motivo }, None, &[&inv[0]]),
            Err(Fallo::NoAplica) => panic!("sí aplica"),
        };
        let winget = Respuesta { candidatos: vec![candidato("X.Otra", "otra", "1.0", "1.1", true)], ..Default::default() };
        resultado(&inv, &[parcial("winget", bien(), Some(winget), &[&inv[1]]), suyo])
    }
}

fn escribir_ficha(raiz: &Path, version: &str, canal: &str, origen: &str) {
    let t = serde_json::json!({"frameworkVersion": version, "channel": canal, "repositoryUrl": origen, "frameworkRevision": revision(version)});
    std::fs::write(raiz.join(r"bin\cache\flutter.version.json"), t.to_string()).unwrap();
}

fn flutter(r: &Resultado) -> Option<&Fila> {
    r.filas.iter().find(|f| f.id == "flutter:sdk")
}

// ---------- Buscar ----------

#[test]
fn una_correccion_se_marca_y_un_cambio_de_rama_no() {
    let r = Equipo::new("correccion", "3.50.2").buscar(Ok(lista()));
    let f = flutter(&r).unwrap();
    assert!(f.marcada && f.estado == Estado::Actualizacion);
    assert_eq!((f.instalada.as_deref(), f.disponible.as_deref()), (Some("3.50.2"), Some("3.50.3")));

    let r = Equipo::new("rama", "3.47.9").buscar(Ok(lista()));
    let f = flutter(&r).unwrap();
    assert!(!f.marcada && f.estado == Estado::SaltoDeRama, "puede romper proyectos");

    let r = Equipo::new("al-dia", "3.50.3").buscar(Ok(lista()));
    assert!(flutter(&r).is_none() && r.cobertura.comprobados == 2 && r.cobertura.sin_fuente == 0);
}

#[test]
fn una_version_modificada_se_ve_pero_no_se_instala() {
    let r = Equipo::new("propia", "3.50.1").buscar(Ok(lista()));
    let f = flutter(&r).unwrap();
    assert!(!f.marcable && f.accion == Accion::Ninguna && f.avisos[0].codigo == "flutter_propio");
}

#[test]
fn ante_la_duda_no_comprobado_y_lo_demas_sigue() {
    let casos: Vec<(&str, Result<String, Aviso>, fn(&Equipo))> = vec![
        ("sin_red", Err(Aviso::new("sin_red")), |_| {}),
        ("flutter_no_reconocida", Ok("<html>".into()), |_| {}),
        ("flutter_no_reconocida", Ok(lista().replace("\"version\":\"3.50.3\"", "\"version\":\"nueva\"")), |_| {}),
        ("flutter_otro_canal", Ok(lista()), |e| e.ficha("3.52.0-0.1.pre", "beta", OFICIAL)),
        ("flutter_otro_canal", Ok(lista()), |e| e.ficha("3.50.2", "stable", "https://github.com/otro/flutter.git")),
        ("flutter_sin_ficha", Ok(lista()), |e| std::fs::remove_file(e.0 .0.join(r"sdk\bin\cache\flutter.version.json")).unwrap()),
    ];
    for (n, (codigo, respuesta, preparar)) in casos.into_iter().enumerate() {
        let e = Equipo::new(&format!("duda-{n}"), "3.50.2");
        preparar(&e);
        let r = e.buscar(respuesta);
        assert!(matches!(&r.proveedores[1].estado, EstadoProveedor::Fallido { motivo } if motivo.codigo == codigo), "{n}: {:?}", r.proveedores[1].estado);
        assert!(flutter(&r).is_none() && !r.todo_al_dia());
        assert!(r.filas.iter().any(|f| f.id == "winget:X.Otra" && f.marcada));
    }
}

#[test]
fn la_estable_nunca_es_una_beta() {
    let p = interpretar(lista().as_bytes()).unwrap();
    assert_eq!((p.estable.as_str(), p.revisiones.len()), ("3.50.3", 3));
    assert!(p.fecha.is_some() && !p.revisiones.contains(&revision("3.52.0-0.1.pre")));
    let beta = lista().replace(&format!("\"stable\":\"{}\"", revision("3.50.3")), &format!("\"stable\":\"{}\"", revision("3.52.0-0.1.pre")));
    assert_eq!(interpretar(beta.as_bytes()), None);
}

// ---------- Actualizar ----------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Averia {
    Nada,
    Cambios,
    Confirmados,
    SinGit,
    Falla,
    SinRed,
    AMedias,
    Miente,
    NoTermina,
}

struct Falsas {
    averia: Averia,
    veces: Arc<AtomicUsize>,
}

impl Acciones for Falsas {
    fn git(&self, raiz: &Path, a: &[&str]) -> Option<String> {
        let version = nucleo::flutter::Ficha::leer(raiz).map(|f| f.version);
        match (a, self.averia) {
            (_, Averia::SinGit) => None,
            (["status", "--porcelain"], Averia::Cambios) => Some(" M packages/flutter/lib/material.dart\n".into()),
            (["status", "--porcelain"], _) => Some(String::new()),
            (["rev-parse", "HEAD"], Averia::Confirmados) => Some("f".repeat(40)),
            (["rev-parse", "HEAD"], _) => Some(format!("{}\n", revision(&version?))),
            _ => panic!("orden inesperada: {a:?}"),
        }
    }
    fn actualizar(&self, raiz: &Path, desde: &Path) -> Result<i32, Aviso> {
        self.veces.fetch_add(1, SeqCst);
        assert_eq!(std::fs::read_dir(desde).unwrap().count(), 0, "se lanza desde una carpeta vacía");
        match self.averia {
            Averia::NoTermina => return Err(Aviso::new("flutter_colgado")),
            Averia::Falla | Averia::SinRed => return Ok(1),
            Averia::Miente => return Ok(0),
            _ => escribir_ficha(raiz, "3.50.3", "stable", OFICIAL),
        }
        Ok(i32::from(self.averia == Averia::AMedias))
    }
    fn lista(&self) -> Result<Vec<u8>, Aviso> {
        Ok(lista().into_bytes())
    }
    fn hay_internet(&self) -> bool {
        self.averia != Averia::SinRed
    }
}

/// Otra app que siempre va bien.
struct Otra;
impl Instalador for Otra {
    fn descargar(&self, _: &Orden, _: &Cancelacion, _: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        Ok(vec![])
    }
    fn instalar(&self, _: &Orden, _: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        Ok(Instalacion { reinicio: true, ..Default::default() })
    }
    fn real(&self, _: &Orden) -> Real {
        Real::SinAplicar
    }
}

fn orden(id: &str, desde: &str, hasta: &str) -> Orden {
    let (proveedor, paquete) = id.split_once(':').unwrap();
    Orden {
        id: id.into(),
        proveedor: proveedor.into(),
        paquete: paquete.into(),
        nombre: id.into(),
        desde: Some(desde.into()),
        hasta: Some(hasta.into()),
        clave_instalado: None,
        tipo: Tipo::Programa,
        ambito: Ambito::Usuario,
        instalador: None,
        depende_de: vec![],
    }
}

/// Cómo acaba Flutter y cuántas veces se ha lanzado `flutter upgrade`.
fn correr(averia: Averia) -> (Desenlace, String, usize) {
    let e = Equipo::new(&format!("lote-{averia:?}"), "3.50.2");
    let veces = Arc::new(AtomicUsize::new(0));
    let suyo = Instala { raiz: Some(e.0 .0.join("sdk")), temporal: e.0 .0.join("temporal"), acciones: Box::new(Falsas { averia, veces: veces.clone() }) };
    let instaladores: HashMap<String, Arc<dyn Instalador>> = HashMap::from([("flutter".to_string(), Arc::new(suyo) as Arc<dyn Instalador>), ("otra".to_string(), Arc::new(Otra))]);
    let ritmo = Ritmo { pausa: Duration::from_millis(1), ..Default::default() };
    let mut d = Datos::abrir(&e.0 .0.join("datos")).unwrap();
    let ordenes = vec![orden("flutter:sdk", "3.50.2", "3.50.3"), orden("otra:x", "1.0", "1.1")];
    let r = Lote { ordenes, instaladores, ritmo, cancelar: Default::default() }.ejecutar(&mut d, &mut |_| {});
    let fin = |n: usize| r[n].fin.clone().unwrap();
    assert!(fin(1).desenlace.bien(), "la otra app no se entera: {averia:?}");
    (fin(0).desenlace, fin(0).motivo.map(|m| m.codigo).unwrap_or_default(), veces.load(SeqCst))
}

#[test]
fn actualiza_con_su_orden_oficial() {
    assert_eq!(correr(Averia::Nada), (Desenlace::Hecha, String::new(), 1));
}

#[test]
fn con_cambios_propios_no_se_lanza() {
    for (averia, motivo) in [(Averia::Cambios, "flutter_cambios"), (Averia::Confirmados, "flutter_propio"), (Averia::SinGit, "flutter_git")] {
        assert_eq!(correr(averia), (Desenlace::RequiereAtencion, motivo.into(), 0), "{averia:?}");
    }
}

#[test]
fn si_falla_se_cuenta_lo_que_ha_pasado() {
    assert_eq!(correr(Averia::Falla), (Desenlace::Fallida, "flutter_fallo".into(), 1));
    assert_eq!(correr(Averia::SinRed), (Desenlace::Fallida, "descarga_fallida".into(), 3), "un corte de red se repite dos veces");
    assert_eq!(correr(Averia::AMedias), (Desenlace::RequiereAtencion, "flutter_a_medias".into(), 1));
    assert_eq!(correr(Averia::Miente), (Desenlace::Fallida, "no_ha_cambiado".into(), 1));
    assert_eq!(correr(Averia::NoTermina), (Desenlace::Incierta, "flutter_colgado".into(), 1), "no se repite");
}
