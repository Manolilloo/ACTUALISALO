//! Herramientas conocidas que no aparecen en el registro. Se miran archivos; no se ejecuta nada.

use crate::modelo::*;
use std::path::{Path, PathBuf};

pub fn leer() -> Vec<Instalado> {
    let mut lugares: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).filter(|d| crate::util::ruta_local(&d.to_string_lossy()).is_some()).collect())
        .unwrap_or_default();
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        lugares.push(PathBuf::from(l).join("spicetify"));
    }
    let mut v = detectar(&lugares);
    if let Some(s) = v.iter_mut().find(|i| i.clave == crate::spicetify::CLAVE) {
        // La que usó la última vez: la deja escrita en su configuración.
        s.version = crate::spicetify::Configuracion::leer(&crate::spicetify::Rutas::del_equipo().datos).ok().and_then(|c| c.con);
    }
    v
}

pub fn detectar(lugares: &[PathBuf]) -> Vec<Instalado> {
    let mut v = vec![];
    if let Some(bin) = lugares.iter().find(|d| d.join("flutter.bat").is_file()) {
        v.push(herramienta("flutter", "Flutter", "Google", version_flutter(bin)));
    }
    if lugares.iter().any(|d| d.join("spicetify.exe").is_file()) {
        // El ejecutable no lleva versión y averiguarla exigiría ejecutarlo.
        v.push(herramienta("spicetify", "Spicetify", "Spicetify", None));
    }
    v
}

fn version_flutter(bin: &Path) -> Option<String> {
    let json = std::fs::read_to_string(bin.join("cache").join("flutter.version.json")).ok();
    json.and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
        .and_then(|j| j["frameworkVersion"].as_str().map(String::from))
        // Versiones antiguas: archivo `version` en la raíz.
        .or_else(|| std::fs::read_to_string(bin.parent()?.join("version")).ok().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty() && s.len() < 64)
}

fn herramienta(id: &str, nombre: &str, fabricante: &str, version: Option<String>) -> Instalado {
    Instalado {
        clave: format!("herramienta:{id}"),
        nombre: nombre.into(),
        version,
        version_del_ejecutable: false,
        fabricante: Some(fabricante.into()),
        origen: Origen::Herramienta,
        ambito: Ambito::Usuario,
        gestor: Gestor::Instalador,
        codigo: None,
        familia: None,
        oculto: None,
        duplicados: vec![],
    }
}
