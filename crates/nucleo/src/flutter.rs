//! Lo que se sabe de Flutter mirando sus archivos. Aquí no se ejecuta ni se cambia nada.

use crate::util::ruta_local;
use std::path::{Path, PathBuf};

/// Clave de Flutter en el inventario.
pub const CLAVE: &str = "herramienta:flutter";
/// Identificador del proveedor.
pub const ID: &str = "flutter";
pub const SDK: &str = "sdk";
const ORIGEN: &str = "https://github.com/flutter/flutter";

/// Carpeta del primer Flutter del PATH, que es el que se usa al escribir `flutter`.
pub fn localizar() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| ruta_local(&d.to_string_lossy()).is_some())
        .find(|d| d.join("flutter.bat").is_file())
        .and_then(|bin| bin.parent().map(Path::to_path_buf))
}

/// Lo que Flutter apunta de sí mismo en `bin\cache\flutter.version.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct Ficha {
    pub version: String,
    pub canal: String,
    pub origen: String,
    pub revision: String,
}

impl Ficha {
    pub fn leer(raiz: &Path) -> Option<Self> {
        let t = std::fs::read_to_string(raiz.join(r"bin\cache\flutter.version.json")).ok()?;
        let j: serde_json::Value = serde_json::from_str(&t).ok()?;
        let campo = |n: &str| j[n].as_str().filter(|v| !v.is_empty() && v.len() < 200).map(String::from);
        Some(Self { version: campo("frameworkVersion")?, canal: campo("channel")?, origen: campo("repositoryUrl")?, revision: campo("frameworkRevision")? })
    }
    /// Canal estable y descargado del repositorio de Google, no de una copia.
    pub fn es_la_estable_oficial(&self) -> bool {
        self.canal == "stable" && self.origen.strip_suffix(".git").unwrap_or(&self.origen) == ORIGEN
    }
}
