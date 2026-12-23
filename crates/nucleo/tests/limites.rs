//! Lo que separa buscar de instalar, y que todo fallo tenga su texto.

use nucleo::actualizar::auxiliar::Auxiliar;
use nucleo::actualizar::Clase;
use std::fs::File;
use std::io::{BufReader, Write};
use std::os::windows::io::OwnedHandle;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn fuentes(carpeta: &str) -> Vec<(PathBuf, String)> {
    let mut v = vec![];
    for e in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(carpeta)).unwrap().flatten() {
        let ruta = e.path();
        if ruta.is_dir() {
            v.extend(fuentes(ruta.to_str().unwrap()));
        } else if ruta.extension().is_some_and(|x| x == "rs") {
            let texto = std::fs::read_to_string(&ruta).unwrap();
            // Sin los comentarios ni las pruebas.
            let codigo = texto.split("#[cfg(test)]").next().unwrap();
            let codigo = codigo.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
            v.push((ruta, codigo));
        }
    }
    assert!(!v.is_empty());
    v
}

#[test]
fn buscar_no_usa_nada_que_instale() {
    // `textos` nombra sus estados, y `datos` crea sus tablas.
    let propios = ["actualizar", "lib.rs", "datos.rs", "textos.rs"];
    for (ruta, codigo) in fuentes("src").into_iter().filter(|(r, _)| !propios.iter().any(|p| r.components().any(|c| c.as_os_str() == *p))) {
        for prohibido in ["instalar::", "actualizar::", "--apply", "[\"install\"", "[\"upgrade\"", "CreateUpdateInstaller", "CreateUpdateDownloader", "BeginInstall", "BeginDownload", "red::bajar", "\"apply\""] {
            assert!(!codigo.contains(prohibido), "{} usa {prohibido}", ruta.display());
        }
    }
}

#[test]
fn todo_fallo_tiene_su_texto() {
    let mut vistos = 0;
    for (ruta, codigo) in ["src/actualizar", "../instalar/src", "../auxiliar/src"].iter().flat_map(|c| fuentes(c)) {
        for marca in ["Aviso::new(\"", "Aviso::con(\"", "Definitivo, \"", "Temporal, \"", "Ocupado, \"", "Atencion, \"", "Incierto, \"", "Cancelado, \"", " mal(\"", "Err(mal(\"", " atencion(\"", "Err(atencion(\""] {
            for resto in codigo.split(marca).skip(1) {
                let c = resto.split('"').next().unwrap();
                vistos += 1;
                assert!(nucleo::textos::existe(&format!("aviso.{c}")), "{}: falta el texto de {c}", ruta.display());
            }
        }
    }
    assert!(vistos > 50, "{vistos}");
}

/// Un auxiliar de mentira: contesta lo que se le diga a cada petición y apunta lo que le llega.
fn simulado(respuestas: Vec<Vec<&'static str>>) -> (Auxiliar, Arc<Mutex<Vec<String>>>) {
    let archivo = |h: OwnedHandle| File::from(h);
    let (lee, pide) = std::io::pipe().unwrap();
    let (recibe, mut contesta) = std::io::pipe().unwrap();
    let llegadas = Arc::new(Mutex::new(vec![]));
    let suyas = llegadas.clone();
    std::thread::spawn(move || {
        let mut lector = BufReader::new(lee);
        for r in respuestas {
            let Ok(Some(l)) = instalar::protocolo::leer_linea(&mut lector) else { return };
            suyas.lock().unwrap().push(String::from_utf8(l.to_vec()).unwrap());
            for x in r {
                let _ = writeln!(contesta, "{x}");
            }
        }
    });
    (Auxiliar::con_tuberias(archivo(pide.into()), archivo(recibe.into())), llegadas)
}

fn pedir(a: &Auxiliar, progreso: &dyn Fn(u8), cancelado: bool) -> Result<instalar::Hecho, instalar::Fallo> {
    a.pedir(instalar::protocolo::Operacion::Terminar {}, progreso, &|| cancelado)
}

fn mensaje(n: u32, c: instalar::protocolo::Contenido) -> &'static str {
    serde_json::to_string(&instalar::protocolo::Mensaje { n, contenido: c }).unwrap().leak()
}

#[test]
fn el_auxiliar_contesta() {
    use instalar::protocolo::Contenido::*;
    let hecho = instalar::Hecho { reinicio: true, avisos: vec![] };
    let (a, _) = simulado(vec![vec![mensaje(1, Progreso(40)), mensaje(9, Bien(Default::default())), mensaje(1, Bien(hecho.clone()))]]);
    let visto = Mutex::new(vec![]);
    assert_eq!(pedir(&a, &|p| visto.lock().unwrap().push(p), false), Ok(hecho));
    assert_eq!(*visto.lock().unwrap(), [40], "y no atiende a respuestas de otra petición");
}

#[test]
fn si_el_auxiliar_desaparece_no_se_supone_nada() {
    for respuestas in [vec![vec![]], vec![vec!["esto no es un mensaje"]]] {
        let (a, _) = simulado(respuestas);
        assert_eq!(pedir(&a, &|_| {}, false).unwrap_err().clase, Clase::Incierto);
        assert_eq!(pedir(&a, &|_| {}, false).unwrap_err().clase, Clase::Incierto, "ni después");
    }
}

#[test]
fn cancelar_llega_al_auxiliar_una_vez() {
    use instalar::protocolo::Contenido::*;
    let fin = mensaje(1, Mal(instalar::Fallo::new(Clase::Cancelado, "cancelado")));
    let (a, llegadas) = simulado(vec![vec![], vec![fin]]);
    assert_eq!(pedir(&a, &|_| {}, true).unwrap_err().clase, Clase::Cancelado);
    let v = llegadas.lock().unwrap();
    assert!(v.len() == 2 && v[1].contains("ancelar"), "{v:?}");
}
