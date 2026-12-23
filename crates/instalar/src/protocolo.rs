//! Lo único que el auxiliar sabe hacer. Cada mensaje es una línea de JSON.
//!
//! No hay órdenes, rutas ni argumentos libres: solo identificadores que se validan aquí y que el
//! auxiliar vuelve a buscar por su cuenta en la fuente oficial.

use crate::{Fallo, Hecho};
use serde::{Deserialize, Serialize};

pub const MAXIMO_LINEA: usize = 8192;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operacion {
    PuntoDeRestauracion {},
    WingetDescargar(Paquete),
    /// Solo vale si este mismo proceso lo ha descargado y comprobado antes.
    WingetInstalar(Paquete),
    WindowsDescargar(Actualizacion),
    WindowsInstalar(Actualizacion),
    /// Lo unido a mano con GitHub. El auxiliar vuelve a preguntar a GitHub y comprueba la huella.
    GithubDescargar(crate::github::Proyecto),
    /// Solo vale si este mismo proceso lo ha descargado y comprobado antes.
    GithubInstalar(crate::github::Proyecto),
    CancelarDescargas {},
    Terminar {},
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Paquete {
    pub id: String,
    pub version: String,
    /// Tipo y arquitectura de lo instalado, para que WinGet elija el mismo instalador.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instalador: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arquitectura: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Actualizacion {
    /// Identificador de Windows Update, en formato GUID.
    pub id: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Peticion {
    pub n: u32,
    pub hacer: Operacion,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Contenido {
    Progreso(u8),
    Bien(Hecho),
    Mal(Fallo),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Mensaje {
    pub n: u32,
    pub contenido: Contenido,
}

pub const INSTALADORES: [&str; 10] = ["burn", "exe", "font", "inno", "msi", "msix", "nullsoft", "portable", "wix", "zip"];
pub const ARQUITECTURAS: [&str; 4] = ["arm64", "neutral", "x64", "x86"];

impl Paquete {
    pub fn valido(&self) -> bool {
        let uno_de = |v: &Option<String>, lista: &[&str]| v.as_deref().is_none_or(|v| lista.contains(&v));
        id_valido(&self.id) && version_valida(&self.version) && uno_de(&self.instalador, &INSTALADORES) && uno_de(&self.arquitectura, &ARQUITECTURAS)
    }
}

impl Operacion {
    pub fn valida(&self) -> bool {
        match self {
            Self::WingetDescargar(p) | Self::WingetInstalar(p) => p.valido(),
            Self::WindowsDescargar(a) | Self::WindowsInstalar(a) => guid_valido(&a.id),
            Self::GithubDescargar(p) | Self::GithubInstalar(p) => p.valido(),
            Self::PuntoDeRestauracion {} | Self::CancelarDescargas {} | Self::Terminar {} => true,
        }
    }
}

/// `Fabricante.Programa`. Nunca empieza por guion, que sería una opción, ni lleva separadores de ruta.
pub fn id_valido(t: &str) -> bool {
    let b = t.as_bytes();
    (3..=128).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && !t.ends_with('.')
        && t.contains('.')
        && !t.contains("..")
        && b.iter().all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(c))
}

pub fn version_valida(t: &str) -> bool {
    let b = t.as_bytes();
    (1..=128).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && !t.contains("..")
        && !t.ends_with(['.', ' '])
        && b.iter().all(|c| c.is_ascii_alphanumeric() || b"._+-() ".contains(c))
}

/// `8-4-4-4-12` cifras hexadecimales, sin llaves.
pub fn guid_valido(t: &str) -> bool {
    t.len() == 36 && t.bytes().enumerate().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == b'-' } else { c.is_ascii_hexdigit() })
}

/// Lee una petición. Cualquier cosa rara es un error, nunca una suposición.
pub fn leer_peticion(linea: &[u8]) -> Option<Peticion> {
    if linea.len() > MAXIMO_LINEA {
        return None;
    }
    serde_json::from_slice::<Peticion>(linea).ok().filter(|p| p.hacer.valida())
}

pub fn escribir(destino: &mut impl std::io::Write, v: &impl Serialize) -> std::io::Result<()> {
    let mut l = serde_json::to_vec(v)?;
    l.push(b'\n');
    destino.write_all(&l)?;
    destino.flush()
}

/// Una línea, con límite. `None` al cerrarse el canal.
pub fn leer_linea(origen: &mut impl std::io::BufRead) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::{BufRead, Read};
    let mut l = vec![];
    let n = origen.by_ref().take(MAXIMO_LINEA as u64 + 1).read_until(b'\n', &mut l)?;
    if n == 0 {
        return Ok(None);
    }
    if l.pop() != Some(b'\n') {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(Some(l))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn leer(t: &str) -> Option<Operacion> {
        leer_peticion(t.as_bytes()).map(|p| p.hacer)
    }

    #[test]
    fn ida_y_vuelta() {
        let p = Paquete { id: "Notepad++.Notepad++".into(), version: "8.9.9.1".into(), instalador: Some("wix".into()), arquitectura: Some("x64".into()) };
        let a = Actualizacion { id: "0fa1201d-4330-4fa8-8ae9-b877473b6441".into() };
        for hacer in [
            Operacion::PuntoDeRestauracion {},
            Operacion::WingetDescargar(p.clone()),
            Operacion::WingetInstalar(p),
            Operacion::WindowsDescargar(a.clone()),
            Operacion::WindowsInstalar(a),
            Operacion::GithubDescargar(crate::github::Proyecto { proyecto: "autor/proyecto".into(), version: "2.7.0".into(), msi: false }),
            Operacion::GithubInstalar(crate::github::Proyecto { proyecto: "autor/proyecto".into(), version: "2.7.0".into(), msi: true }),
            Operacion::CancelarDescargas {},
            Operacion::Terminar {},
        ] {
            let x = Peticion { n: 7, hacer };
            let mut b = vec![];
            escribir(&mut b, &x).unwrap();
            let l = leer_linea(&mut &b[..]).unwrap().unwrap();
            assert_eq!(leer_peticion(&l), Some(x));
        }
    }

    #[test]
    fn rechaza_todo_lo_que_no_conoce() {
        assert!(leer(r#"{"n":1,"hacer":{"op":"winget_instalar","id":"A.B","version":"1.0"}}"#).is_some());
        for malo in [
            r#"{"n":1,"hacer":{"op":"ejecutar","orden":"cmd.exe"}}"#,
            r#"{"n":1,"hacer":{"op":"winget_instalar","id":"A.B","version":"1.0","argumentos":"/x"}}"#,
            r#"{"n":1,"hacer":{"op":"winget_instalar","id":"A.B"}}"#,
            r#"{"n":-1,"hacer":{"op":"terminar"}}"#,
            r#"{"n":1,"hacer":{"op":"winget_instalar","id":"--manifest","version":"1.0"}}"#,
            r#"{"n":1,"hacer":{"op":"winget_instalar","id":"A.B","version":"1.0","instalador":"--override"}}"#,
            r#"{"n":1,"hacer":{"op":"winget_instalar","id":"A.B","version":"1.0","arquitectura":"x64 --force"}}"#,
            r#"{"n":1,"hacer":{"op":"windows_instalar","id":"0fa1201d-4330-4fa8-8ae9-b877473b6441' or '1'='1"}}"#,
            "",
            "{}",
            "cmd.exe /c calc",
        ] {
            assert!(leer(malo).is_none(), "{malo}");
        }
        let enorme = format!(r#"{{"n":1,"hacer":{{"op":"terminar"}}{}}}"#, " ".repeat(MAXIMO_LINEA));
        assert!(leer(&enorme).is_none());
    }

    #[test]
    fn identificadores() {
        for bueno in ["7zip.7zip", "Notepad++.Notepad++", "Microsoft.VCRedist.2015+.x64", "Python.Python.3.12", "a_b.c-d"] {
            assert!(id_valido(bueno), "{bueno}");
        }
        for malo in ["", "a", "sinpunto", "-a.b", "--id.x", ".a.b", "a.b.", "a..b", r"a.b\c", "a.b/c", "a.b c", "a.b\"", "a.b\n", "a.b:c", "á.b", "a.b%TEMP%", &"a.".repeat(80)] {
            assert!(!id_valido(malo), "{malo}");
        }
        for buena in ["1.0", "8.9.9.1", "2026.2.3.6", "py310_25.1.1-2", "1.0 (64)", "v2+b1"] {
            assert!(version_valida(&buena), "{buena}");
        }
        for mala in ["", "-1", "1..2", "1.", r"1\..\2", "1/2", "1\"", "1;2", "1&2", "< 1.0", "1.0 ", "1\r\n2"] {
            assert!(!version_valida(mala), "{mala:?}");
        }
        assert!(!guid_valido("{0fa1201d-4330-4fa8-8ae9-b877473b644}"));
        assert!(!guid_valido("0fa1201d-4330-4fa8-8ae9-b877473b644g"));
    }

    #[test]
    fn lineas_con_limite() {
        assert!(leer_linea(&mut &vec![b'a'; MAXIMO_LINEA * 2][..]).is_err());
        assert!(leer_linea(&mut &b"a medias"[..]).is_err());
        assert_eq!(leer_linea(&mut &b""[..]).unwrap(), None);
    }
}
