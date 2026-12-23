//! Inventario de solo lectura. Guarda caché y vuelve a leer solo lo que ha cambiado.

pub mod appx;
pub mod drivers;
pub mod herramientas;
pub mod registro;

use crate::modelo::*;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// Clave → (marca de la última lectura, dato leído).
pub type Cache = HashMap<String, (u64, Instalado)>;

#[derive(Clone, Debug, Default)]
pub struct Inventario {
    pub elementos: Vec<Instalado>,
    pub cache: Cache,
    /// Partes que no se han podido leer.
    pub avisos: Vec<Aviso>,
}

pub fn leer(anterior: &Cache) -> Inventario {
    let _com = crate::util::Com::iniciar();
    let mut cache = Cache::new();
    let mut avisos = vec![];
    let mut e = registro::leer(anterior, &mut cache);
    if e.is_empty() {
        avisos.push(Aviso::new("inventario_registro"));
    }
    match appx::leer(anterior, &mut cache) {
        Ok(a) => e.extend(a),
        Err(x) => avisos.push(Aviso::con("inventario_appx", crate::util::texto_de_error(&x))),
    }
    e.extend(drivers::leer(anterior, &mut cache));
    e.extend(herramientas::leer());
    Inventario { elementos: crate::identidad::unir_duplicados(e), cache, avisos }
}

/// Cambia si se instala, quita o actualiza algo. Sirve para saber si una búsqueda sigue valiendo.
pub fn huella(inventario: &[Instalado]) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    let mut v: Vec<_> = inventario.iter().map(|i| (&i.clave, &i.version)).collect();
    v.sort();
    v.hash(&mut h);
    h.finish()
}
