//! Piezas para instalar. La búsqueda no depende de esta biblioteca.

pub mod confianza;
pub mod eleccion;
pub mod github;
pub mod protocolo;
pub mod winget;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Clase {
    /// Puede salir bien si se repite: red, servidor.
    Temporal,
    /// Hay otro instalador trabajando (MSI 1618). Se espera.
    Ocupado,
    Definitivo,
    /// Hace falta que el usuario haga algo.
    Atencion,
    /// Se perdió el contacto a mitad. No se repite sin mirar antes.
    Incierto,
    Cancelado,
}

/// Errores de conexión de Windows: los de WinINet y WinHTTP, y los equivalentes de Windows Update.
pub fn es_de_red(codigo: u32) -> bool {
    matches!(codigo, 0x8007_2EE0..=0x8007_2F8F | 0x8024_4000..=0x8024_4FFF | 0x8024_0438 | 0x8024_001E | 0x8024_A105)
}

/// Fallo con un código de `textos/es.txt` y sus datos.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Fallo {
    pub clase: Clase,
    pub codigo: String,
    #[serde(default)]
    pub datos: Vec<String>,
}

impl Fallo {
    pub fn new(clase: Clase, codigo: &str) -> Self {
        Self { clase, codigo: codigo.into(), datos: vec![] }
    }
    pub fn con(clase: Clase, codigo: &str, dato: impl Into<String>) -> Self {
        Self { clase, codigo: codigo.into(), datos: vec![dato.into()] }
    }
}

/// Lo que ha salido bien, con lo que convenga contar.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Hecho {
    #[serde(default)]
    pub reinicio: bool,
    /// Códigos de aviso, por ejemplo `sin_firma`.
    #[serde(default)]
    pub avisos: Vec<String>,
}
