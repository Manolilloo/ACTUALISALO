//! Flutter con su propia orden, `flutter upgrade`, sin permisos de administrador y sin `--force`.
//!
//! Esa orden deja la carpeta exactamente como la versión nueva: descartaría los cambios que el usuario
//! haya guardado allí con Git. Por eso antes se comprueba que está tal como la publica Google.

use super::*;
use crate::flutter::*;
use crate::proveedores::flutter::{interpretar, LISTA, SERVIDOR};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const SIN_VENTANA: u32 = 0x0800_0000;
/// Baja varios cientos de MB y se vuelve a compilar.
const PACIENCIA: Duration = Duration::from_secs(45 * 60);

/// Lo que toca el equipo. Las pruebas ponen lo suyo.
pub trait Acciones: Send + Sync {
    /// Salida de una orden de Git de solo consulta, si ha ido bien.
    fn git(&self, raiz: &Path, argumentos: &[&str]) -> Option<String>;
    /// Código de salida de `flutter upgrade`. `Err` solo si no termina.
    fn actualizar(&self, raiz: &Path, desde: &Path) -> Result<i32, Aviso>;
    fn lista(&self) -> Result<Vec<u8>, Aviso>;
    fn hay_internet(&self) -> bool;
}

pub struct Flutter {
    pub raiz: Option<PathBuf>,
    pub temporal: PathBuf,
    pub acciones: Box<dyn Acciones>,
}

fn atencion(codigo: &str) -> Error {
    Error::new(Clase::Atencion, Aviso::new(codigo))
}

impl Flutter {
    pub fn del_equipo(temporal: PathBuf) -> Self {
        Self { raiz: localizar(), temporal, acciones: Box::new(Reales) }
    }

    fn revision(&self, raiz: &Path) -> Option<String> {
        self.acciones.git(raiz, &["rev-parse", "HEAD"]).map(|t| t.trim().to_string())
    }

    /// Nada propio que se pueda perder y todo listo para empezar. Devuelve carpeta y revisión.
    fn comprobar(&self) -> Result<(&Path, String), Error> {
        let raiz = self.raiz.as_deref().ok_or_else(|| atencion("flutter_ausente"))?;
        if !Ficha::leer(raiz).is_some_and(|f| f.es_la_estable_oficial()) {
            return Err(atencion("flutter_propio"));
        }
        let revision = self.revision(raiz).ok_or_else(|| atencion("flutter_git"))?;
        let cambios = self.acciones.git(raiz, &["status", "--porcelain"]).ok_or_else(|| atencion("flutter_git"))?;
        if !cambios.trim().is_empty() {
            return Err(atencion("flutter_cambios"));
        }
        let lista = self.acciones.lista().map_err(|a| Error::new(if a.codigo == "sin_red" { Clase::Temporal } else { Clase::Definitivo }, a))?;
        let p = interpretar(&lista).ok_or_else(|| Error::new(Clase::Definitivo, Aviso::new("flutter_no_reconocida")))?;
        if !p.revisiones.contains(&revision) {
            return Err(atencion("flutter_propio"));
        }
        let ensayo = raiz.join(r"bin\cache\.actualisalo");
        std::fs::write(&ensayo, "").and_then(|_| std::fs::remove_file(&ensayo)).map_err(|_| atencion("flutter_sin_permiso"))?;
        Ok((raiz, revision))
    }
}

impl Instalador for Flutter {
    /// `flutter upgrade` baja e instala de una vez: aquí solo se mira si se puede.
    fn descargar(&self, o: &Orden, _: &Cancelacion, _: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        if o.paquete != SDK {
            return Err(Error::new(Clase::Definitivo, Aviso::new("paquete_no_valido")));
        }
        self.comprobar().map(|_| vec![])
    }

    fn instalar(&self, _: &Orden, _: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        let (raiz, antes) = self.comprobar()?;
        // Si se lanza desde un proyecto, también le cambia sus paquetes. Se hace desde una carpeta vacía.
        let vacia = self.temporal.join("flutter");
        std::fs::create_dir_all(&vacia).map_err(|_| Error::new(Clase::Definitivo, Aviso::new("sin_carpeta")))?;
        let codigo = self.acciones.actualizar(raiz, &vacia).map_err(|a| Error::new(Clase::Incierto, a))?;
        if codigo == 0 {
            return Ok(Instalacion::default());
        }
        if self.revision(raiz).is_some_and(|r| r != antes) {
            // Ya es la nueva, pero le falta bajar o preparar algo. Lo termina ella sola al usarla.
            return Ok(Instalacion { atencion: Some(Aviso::new("flutter_a_medias")), ..Default::default() });
        }
        Err(match self.acciones.hay_internet() {
            true => Error::new(Clase::Definitivo, Aviso::con("flutter_fallo", codigo.to_string())),
            false => Error::new(Clase::Temporal, Aviso::new("descarga_fallida")),
        })
    }

    fn real(&self, _: &Orden) -> Real {
        self.raiz.as_deref().and_then(Ficha::leer).map_or(Real::Desconocido, |f| Real::Version(f.version))
    }
}

struct Reales;

impl Acciones for Reales {
    fn git(&self, raiz: &Path, argumentos: &[&str]) -> Option<String> {
        // Como Flutter: el Git del equipo y, si no hay, el que trae él.
        let propio = raiz.join(r"bin\mingit\cmd\git.exe");
        let mut hijo = [PathBuf::from("git"), propio].iter().find_map(|g| {
            Command::new(g).arg("-C").arg(raiz).args(argumentos).creation_flags(SIN_VENTANA).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()
        })?;
        let mut t = String::new();
        hijo.stdout.take()?.take(1 << 20).read_to_string(&mut t).ok()?;
        (esperar_a(&mut hijo, Duration::from_secs(60)) == Some(0)).then_some(t)
    }

    fn actualizar(&self, raiz: &Path, desde: &Path) -> Result<i32, Aviso> {
        let hijo = Command::new(raiz.join(r"bin\flutter.bat"))
            .arg("upgrade")
            .current_dir(desde)
            .creation_flags(SIN_VENTANA)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut hijo) = hijo else { return Ok(-1) };
        esperar_a(&mut hijo, PACIENCIA).ok_or_else(|| Aviso::new("flutter_colgado"))
    }

    fn lista(&self) -> Result<Vec<u8>, Aviso> {
        crate::red::pedir(SERVIDOR, 443, LISTA)
    }

    fn hay_internet(&self) -> bool {
        previo::hay_internet()
    }
}
