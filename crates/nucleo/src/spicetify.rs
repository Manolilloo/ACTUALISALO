//! Lo que se sabe de Spotify y Spicetify mirando sus archivos. Aquí no se ejecuta ni se cambia nada.
//!
//! Los nombres y el significado de cada cosa salen del código de Spicetify 2.46.7.

use crate::modelo::Instalado;
use crate::util::ruta_local;
pub use crate::version::tres_cifras as version_valida;
use crate::version::{leer, Lectura};
use std::path::{Path, PathBuf};

/// Clave de Spicetify en el inventario.
pub const CLAVE: &str = "herramienta:spicetify";
/// Identificador del proveedor y de sus filas.
pub const ID: &str = "spicetify";
pub const PROGRAMA: &str = "cli";
pub const REPARAR: &str = "personalizacion";
/// Spotify en el catálogo de WinGet.
pub const SPOTIFY_WINGET: &str = "Spotify.Spotify";
/// Aviso de que otra fila, la de su dato, tiene que ir antes.
pub const PRIMERO: &str = "spicetify_primero";

#[derive(Clone, Debug)]
pub struct Rutas {
    pub programa: Option<PathBuf>,
    /// La carpeta donde lo deja su instalador oficial. En otro sitio lo mantiene otro gestor.
    pub propia: PathBuf,
    /// Configuración, temas, extensiones y apps del usuario.
    pub datos: PathBuf,
    /// Spotify de escritorio: siempre se instala aquí.
    pub spotify: PathBuf,
}

impl Rutas {
    pub fn del_equipo() -> Self {
        let carpeta = |v: &str| PathBuf::from(std::env::var_os(v).unwrap_or_default());
        let propia = carpeta("LOCALAPPDATA").join("spicetify");
        let en_el_path = || {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .filter(|d| ruta_local(&d.to_string_lossy()).is_some())
                .map(|d| d.join("spicetify.exe"))
                .find(|p| p.is_file())
        };
        Self {
            programa: Some(propia.join("spicetify.exe")).filter(|p| p.is_file()).or_else(en_el_path),
            datos: std::env::var_os("SPICETIFY_CONFIG").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| carpeta("APPDATA").join("spicetify")),
            spotify: carpeta("APPDATA").join("Spotify"),
            propia,
        }
    }
    pub fn apps(&self) -> PathBuf {
        self.spotify.join("Apps")
    }
    pub fn es_propia(&self) -> bool {
        self.programa.as_ref().is_some_and(|p| p.parent() == Some(&self.propia))
    }
    /// Spicetify apunta en su configuración qué Spotify personaliza. Solo vale el de siempre.
    pub fn es_el_spotify_de_siempre(&self, c: &Configuracion) -> bool {
        let n = |p: &Path| p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
        c.spotify.as_ref().is_none_or(|p| n(p) == n(&self.spotify))
    }
    /// Versión de Spotify la última vez que se abrió. Es la que Spicetify toma por buena.
    pub fn ultima_abierta(&self) -> Option<String> {
        valor(&std::fs::read_to_string(self.spotify.join("prefs")).ok()?, "", "app.last-launched-version")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Configuracion {
    pub spotify: Option<PathBuf>,
    /// Versión de Spotify que se personalizó por última vez. Vacía si nunca se ha hecho.
    pub aplicada_a: Option<String>,
    /// Versión de Spicetify con la que se hizo.
    pub con: Option<String>,
}

impl Configuracion {
    /// Sin archivo, Spicetify está instalado pero nunca se ha usado.
    pub fn leer(datos: &Path) -> std::io::Result<Self> {
        match std::fs::read_to_string(datos.join("config-xpui.ini")) {
            Ok(t) => Ok(Self {
                spotify: valor(&t, "Setting", "spotify_path").map(PathBuf::from),
                aplicada_a: valor(&t, "Backup", "version"),
                con: valor(&t, "Backup", "with"),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub fn en_uso(&self) -> bool {
        self.aplicada_a.is_some() || self.con.is_some()
    }
}

/// Valor de un archivo INI, sin comillas. `None` si falta o está vacío.
fn valor(texto: &str, seccion: &str, clave: &str) -> Option<String> {
    let mut actual = "";
    for l in texto.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(s) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            actual = s.trim();
        } else if let Some((_, v)) = l.split_once('=').filter(|(k, _)| actual == seccion && k.trim() == clave) {
            let v = v.trim().trim_matches(['"', '`']).trim();
            return (!v.is_empty()).then(|| v.to_string());
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apariencia {
    /// Como lo deja Spotify: sus paquetes `.spa`.
    Original,
    /// Con los paquetes abiertos en carpetas, como los deja Spicetify.
    Personalizado,
    /// Las dos cosas: Spotify se ha actualizado encima.
    Mezclado,
    Vacio,
}

/// El mismo criterio que usa Spicetify.
pub fn estado(apps: &Path) -> std::io::Result<Apariencia> {
    let (mut paquetes, mut carpetas) = (false, false);
    for e in std::fs::read_dir(apps)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            carpetas = true;
        } else if e.file_name().to_string_lossy().ends_with(".spa") {
            paquetes = true;
        }
    }
    Ok(match (paquetes, carpetas) {
        (true, true) => Apariencia::Mezclado,
        (true, false) => Apariencia::Original,
        (false, true) => Apariencia::Personalizado,
        (false, false) => Apariencia::Vacio,
    })
}

pub fn es_spotify_de_escritorio(i: &Instalado) -> bool {
    i.codigo.as_deref() == Some("spotify")
}

pub fn es_spotify_de_la_store(i: &Instalado) -> bool {
    i.familia.as_deref().is_some_and(|f| f.starts_with("spotifyab.spotifymusic_"))
}

/// ¿Está `version` dentro de lo que Spicetify declara? `1.3.9.123.gabc` cabe en `1.3.9`.
pub fn cabe(version: &str, hasta: &str) -> bool {
    match (leer(version), leer(hasta)) {
        (Lectura::Exacta(v), Lectura::Exacta(h)) => {
            let n = h.partes.len();
            v.partes.len() >= n && v.partes[..n] <= h.partes[..]
        }
        _ => false,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn lee_la_configuracion() {
        let t = "[Setting]\r\nspotify_path = C:\\Users\\x\\AppData\\Roaming\\Spotify\r\nversion = no\r\n\r\n; DO NOT CHANGE!\r\n[Backup]\r\nversion = 1.3.7.100.gabc\r\nwith    = 2.46.5\r\n";
        assert_eq!(valor(t, "Backup", "version").as_deref(), Some("1.3.7.100.gabc"));
        assert_eq!(valor(t, "Backup", "with").as_deref(), Some("2.46.5"));
        assert_eq!(valor(t, "Setting", "spotify_path").as_deref(), Some(r"C:\Users\x\AppData\Roaming\Spotify"));
        assert_eq!(valor("[Backup]\nversion =\n", "Backup", "version"), None);
        assert_eq!(valor("a=1\napp.last-launched-version=\"1.3.9.1.gx\"\n", "", "app.last-launched-version").as_deref(), Some("1.3.9.1.gx"));
    }

    #[test]
    fn compatibilidad() {
        for (v, hasta, si) in [
            ("1.3.9.2972.g6a2b09afd11e", "1.3.9", true),
            ("1.2.99.1.gx", "1.3.9", true),
            ("1.3.10.1.gx", "1.3.9", false),
            ("1.3.13.2972.g6a2b09afd11e", "1.3.9", false),
            ("2.0.0.1.gx", "1.3.9", false),
            ("1.3", "1.3.9", false),
            ("rara", "1.3.9", false),
        ] {
            assert_eq!(cabe(v, hasta), si, "{v}");
        }
        assert!(version_valida("2.46.7"));
        for v in ["2.46", "2.46.7.1", "2.46.x", "2.46.7/..", "", "v2.46.7"] {
            assert!(!version_valida(v), "{v}");
        }
    }
}
