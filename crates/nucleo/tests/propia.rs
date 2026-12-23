//! ACTUALISALO se actualiza a sí misma. Las publicaciones son de mentira y están en una carpeta temporal.

use nucleo::actualizar::propia::{interpretar, limpiar_notas, novedades, preparar, Fuente, PROYECTO};
use nucleo::proveedores::Cancelacion;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const PIEZAS: [&str; 3] = ["Microsoft.Management.Deployment.winmd", "actualisalo-auxiliar.exe", "actualisalo.exe"];
/// SHA-256 de «abc».
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn publicada(version: &str) -> Value {
    let archivo = |n: &str| json!({ "name": n, "size": 3, "digest": format!("sha256:{ABC}"), "browser_download_url": format!("https://github.com/{PROYECTO}/releases/download/v{version}/{n}") });
    json!({ "tag_name": format!("v{version}"), "draft": false, "prerelease": false, "body": "## Novedades\n\n- **Más** rápida\n- Usa `Salo`", "assets": PIEZAS.map(archivo) })
}

fn leer(j: &Value, actual: &str) -> Result<Option<String>, String> {
    interpretar(j.to_string().as_bytes(), actual).map(|n| n.map(|n| n.version)).map_err(|a| a.codigo)
}

#[test]
fn solo_hacia_delante_y_completa() {
    let j = publicada("0.10.0");
    assert_eq!(leer(&j, "0.9.9"), Ok(Some("0.10.0".into())), "se comparan números, no letras");
    assert_eq!(leer(&j, "0.10.0"), Ok(None));
    assert_eq!(leer(&j, "1.0.0"), Ok(None), "nunca hacia atrás");
    let con = |cambio: &dyn Fn(&mut Value)| {
        let mut x = j.clone();
        cambio(&mut x);
        leer(&x, "0.9.9").unwrap_err()
    };
    assert_eq!(con(&|x| x["prerelease"] = true.into()), "github_respuesta_rara");
    assert_eq!(con(&|x| x["draft"] = true.into()), "github_respuesta_rara");
    assert_eq!(con(&|x| x["tag_name"] = "v0.10".into()), "github_respuesta_rara");
    assert_eq!(con(&|x| x["assets"][1]["name"] = "otra.exe".into()), "propia_incompleta");
    assert_eq!(con(&|x| x["assets"][2]["digest"] = Value::Null), "propia_incompleta");
    assert_eq!(con(&|x| x["assets"][2]["size"] = (1u64 << 40).into()), "propia_incompleta");
    assert_eq!(con(&|x| x["assets"][0]["browser_download_url"] = "https://example.com/x".into()), "propia_incompleta");
}

#[test]
fn las_notas_se_leen_sin_formato() {
    assert_eq!(limpiar_notas("## Novedades\n\n- **Más** rápida\n- Usa `Salo`"), "• Más rápida\n• Usa Salo");
    assert_eq!(limpiar_notas(&"- x\n".repeat(50)).lines().count(), 6);
}

struct Sitio(PathBuf);
impl Sitio {
    fn new(nombre: &str) -> Self {
        let d = std::env::temp_dir().join(format!("actualisalo-publicada-{}-{nombre}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for x in ["app", "web"] {
            std::fs::create_dir_all(d.join(x)).unwrap();
        }
        for n in PIEZAS {
            std::fs::write(d.join("app").join(n), "vieja").unwrap();
            std::fs::write(d.join("web").join(n), "abc").unwrap();
        }
        std::fs::write(d.join("web/latest.json"), publicada("9.0.0").to_string()).unwrap();
        Self(d)
    }
    fn app(&self) -> PathBuf {
        self.0.join("app")
    }
}
impl Drop for Sitio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn intactas(app: &Path) -> bool {
    std::fs::read_dir(app).unwrap().count() == 3 && PIEZAS.iter().all(|n| std::fs::read(app.join(n)).unwrap() == b"vieja")
}

/// En una sola prueba: solo se puede preparar una a la vez.
#[test]
fn preparar_no_toca_lo_que_se_usa() {
    let s = Sitio::new("preparar");
    let f = || Fuente::carpeta(s.0.join("web"));
    let mirar = |actual: &str| preparar(&f(), actual, &s.app(), &Cancelacion::default());
    assert!(mirar("9.0.0").unwrap().is_none());

    let lista = mirar("0.1.0").unwrap().expect("hay una nueva");
    assert_eq!(lista.version, "9.0.0");
    assert!(PIEZAS.iter().all(|n| std::fs::read(s.app().join(n)).unwrap() == b"vieja"));
    assert_eq!(mirar("0.1.0").err().unwrap().codigo, "propia_otra_abierta");
    drop(lista);
    assert!(intactas(&s.app()), "si no se pone, no deja nada");

    // Un archivo que no es el publicado: se descarta todo.
    std::fs::write(s.0.join("web").join(PIEZAS[2]), "abx").unwrap();
    assert_eq!(mirar("0.1.0").err().unwrap().codigo, "hash_incorrecto");
    std::fs::write(s.0.join("web").join(PIEZAS[2]), "a").unwrap();
    assert_eq!(mirar("0.1.0").err().unwrap().codigo, "descarga_fallida");
    std::fs::remove_file(s.0.join("web").join(PIEZAS[1])).unwrap();
    assert_eq!(mirar("0.1.0").err().unwrap().codigo, "descarga_fallida");
    assert!(intactas(&s.app()));
}

#[test]
fn las_novedades_salen_una_vez() {
    let s = Sitio::new("novedades");
    let poner = |v: &str| std::fs::write(s.0.join("novedades.json"), json!({ "version": v, "notas": "• Una" }).to_string()).unwrap();
    poner("0.3.0");
    assert_eq!(novedades(&s.0, "0.3.0").unwrap().notas, "• Una");
    assert!(novedades(&s.0, "0.3.0").is_none());
    poner("0.4.0");
    assert!(novedades(&s.0, "0.3.0").is_none(), "al final no se cambió");
}
