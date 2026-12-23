//! Un adaptador por fuente. Para añadir uno basta implementar `Proveedor` y ponerlo en `todos`.

pub mod fabricantes;
pub mod github;
pub mod flutter;
pub mod nvidia;
pub mod portables;
pub mod spicetify;
pub mod store;
pub mod windows_update;
pub mod winget;

use crate::modelo::*;
use crate::politicas::Ajustes;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Lo que cada proveedor declara de sí mismo.
#[derive(Serialize, Clone, Debug)]
pub struct Ficha {
    pub id: &'static str,
    pub nombre: &'static str,
    pub detecta: bool,
    pub descarga: bool,
    pub instala: bool,
    pub elige_canal: bool,
    pub abre_app: Option<Destino>,
    pub requiere_admin_para_buscar: bool,
    pub limite: Duration,
}

#[derive(Clone, Debug, Default)]
pub struct Cancelacion(Arc<AtomicBool>);

impl Cancelacion {
    pub fn cancelar(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn cancelado(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fallo {
    /// No hace falta en este equipo.
    NoAplica,
    Error(Aviso),
}

impl From<Aviso> for Fallo {
    fn from(a: Aviso) -> Self {
        Self::Error(a)
    }
}

pub trait Proveedor: Send + Sync {
    fn ficha(&self) -> Ficha;
    /// ¿Debería poder comprobar esto? Sirve para contar lo que se queda sin mirar si falla.
    fn le_corresponde(&self, i: &Instalado) -> bool;
    /// Consulta. No puede modificar nada. Se ejecuta en su propio hilo y conviene que atienda a
    /// `cancelar`, aunque el motor deja de esperarla en cualquier caso.
    fn consultar(&self, inventario: &[Instalado], cancelar: &Cancelacion) -> Result<Respuesta, Fallo>;
    /// ¿Vale una respuesta reciente si no ha cambiado lo instalado?
    fn reutilizable(&self) -> bool {
        true
    }
    /// Distingue respuestas guardadas con opciones distintas.
    fn variante(&self) -> &'static str {
        ""
    }
}

/// Todos los proveedores. Crearlos no carga nada: cada uno trabaja al consultar.
pub fn todos(ajustes: &Ajustes, carpeta_datos: PathBuf) -> Vec<Arc<dyn Proveedor>> {
    vec![
        Arc::new(winget::Winget { enlaces: ajustes.enlaces.clone(), ..Default::default() }),
        Arc::new(windows_update::WindowsUpdate),
        Arc::new(store::Store::new(carpeta_datos.clone())),
        Arc::new(nvidia::Nvidia { preferencia: ajustes.nvidia }),
        Arc::new(spicetify::Spicetify::default()),
        Arc::new(flutter::Flutter::default()),
        Arc::new(fabricantes::Fabricantes),
        Arc::new(portables::Portables { carpeta: ajustes.portables.clone() }),
        Arc::new(github::Github { enlaces: ajustes.enlaces.iter().filter(|e| !e.github.is_empty()).cloned().collect(), copias: carpeta_datos.clone() }),
    ]
}
