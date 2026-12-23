//! Descargar e instalar lo que el usuario ha marcado. La búsqueda no usa nada de aquí.

pub mod auxiliar;
pub mod diario;
pub mod ejecutor;
pub mod flutter;
pub mod fuentes;
pub mod github;
pub mod lote;
pub mod plan;
pub mod previo;
pub mod propia;
pub mod spicetify;

use crate::modelo::*;
use crate::proveedores::Cancelacion;
use crate::version::{comparar, leer, Comparacion, Lectura};
use serde::{Deserialize, Serialize};

/// Una actualización concreta ya aceptada por el usuario.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Orden {
    /// Identificador de la fila: `proveedor:paquete`.
    pub id: String,
    pub proveedor: String,
    pub paquete: String,
    pub nombre: String,
    pub desde: Option<String>,
    pub hasta: Option<String>,
    pub clave_instalado: Option<String>,
    pub tipo: Tipo,
    pub ambito: Ambito,
    /// Tipo de instalador de lo instalado, si la fuente lo da.
    #[serde(default)]
    pub instalador: Option<String>,
    #[serde(default)]
    pub depende_de: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Desenlace {
    Hecha,
    /// Se había actualizado sola antes de llegarle el turno.
    YaEstaba,
    /// Instalada, pero no termina hasta reiniciar.
    PendienteDeReiniciar,
    Fallida,
    Omitida,
    RequiereAtencion,
    Cancelada,
    /// No se sabe cómo ha quedado. No se repite sola.
    Incierta,
}

impl Desenlace {
    pub fn bien(self) -> bool {
        matches!(self, Self::Hecha | Self::YaEstaba | Self::PendienteDeReiniciar)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Fin {
    pub desenlace: Desenlace,
    #[serde(default)]
    pub motivo: Option<Aviso>,
    /// Cosas que conviene saber aunque haya ido bien, como que no estaba firmada.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub avisos: Vec<Aviso>,
}

impl Fin {
    pub fn new(desenlace: Desenlace) -> Self {
        Self { desenlace, motivo: None, avisos: vec![] }
    }
    pub fn por(desenlace: Desenlace, motivo: Aviso) -> Self {
        Self { desenlace, motivo: Some(motivo), avisos: vec![] }
    }
}

/// Qué hay de verdad en el equipo.
#[derive(Clone, Debug, PartialEq)]
pub enum Real {
    Version(String),
    /// Para lo que no tiene versión, como las actualizaciones de Windows.
    Aplicada,
    SinAplicar,
    Desconocido,
}

/// ¿Está ya la versión pedida? `None` si no se puede saber.
pub fn conseguida(o: &Orden, real: &Real) -> Option<bool> {
    let v = match real {
        Real::Aplicada => return Some(true),
        Real::SinAplicar => return Some(false),
        Real::Desconocido => return None,
        Real::Version(v) => v,
    };
    let hasta = o.hasta.as_deref()?;
    if v == hasta {
        return Some(true);
    }
    let (Lectura::Exacta(actual), Lectura::Exacta(pedida)) = (leer(v), leer(hasta)) else {
        return (o.desde.as_deref() == Some(v)).then_some(false);
    };
    // Android Studio registra «2026.2» aunque tenga la 2026.2.3: no se puede saber.
    if actual.es_resumen_de(&pedida) {
        return None;
    }
    match comparar(&actual, &pedida, &o.nombre) {
        Comparacion::Igual | Comparacion::InstaladaMasNueva => Some(true),
        Comparacion::HayNueva | Comparacion::SaltoDeRama => Some(false),
        Comparacion::NoComparable => (o.desde.as_deref() == Some(v)).then_some(false),
    }
}

pub use instalar::Clase;

#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    pub clase: Clase,
    pub aviso: Aviso,
}

impl From<instalar::Fallo> for Error {
    fn from(f: instalar::Fallo) -> Self {
        Self { clase: f.clase, aviso: Aviso { codigo: f.codigo, datos: f.datos } }
    }
}

impl Error {
    pub fn new(clase: Clase, aviso: Aviso) -> Self {
        Self { clase, aviso }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instalacion {
    pub reinicio: bool,
    pub avisos: Vec<Aviso>,
    /// La versión nueva está, pero el usuario tiene que hacer algo.
    pub atencion: Option<Aviso>,
}

/// Lo que sabe hacer cada fuente para instalar.
pub trait Instalador: Send + Sync {
    /// Baja y comprueba. Debe atender a `cancelar`. Devuelve lo que convenga contar al usuario.
    fn descargar(&self, o: &Orden, cancelar: &Cancelacion, progreso: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error>;
    /// Instala sin reiniciar nunca. Una vez empezada no se corta.
    fn instalar(&self, o: &Orden, progreso: &dyn Fn(u8)) -> Result<Instalacion, Error>;
    /// Mira el equipo, no lo que dijo el instalador.
    fn real(&self, o: &Orden) -> Real;
}

/// `None` si se pasa de tiempo. No lo cierra: podría estar a medias.
fn esperar_a(hijo: &mut std::process::Child, limite: std::time::Duration) -> Option<i32> {
    let fin = std::time::Instant::now() + limite;
    while std::time::Instant::now() < fin {
        match hijo.try_wait() {
            Ok(Some(s)) => return Some(s.code().unwrap_or(-1)),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(_) => return None,
        }
    }
    None
}
