//! Instala lo que el usuario unió a mano con un proyecto de GitHub. Lo de todo el equipo va por el
//! auxiliar, que lo vuelve a mirar en GitHub; lo del usuario se baja y comprueba aquí, sin elevar.

use super::fuentes::{avisos, de_descarga, sin_permisos, ConPermisos};
use super::*;
use instalar::github::{Bajado, Proyecto};
use instalar::protocolo::Operacion;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct Github {
    pub auxiliar: ConPermisos,
    /// Carpeta temporal para lo que se instala sin elevar.
    pub temporal: PathBuf,
    bajados: Mutex<HashMap<String, Bajado>>,
}

impl Github {
    pub fn new(auxiliar: ConPermisos, temporal: PathBuf) -> Self {
        Self { auxiliar, temporal, bajados: Default::default() }
    }
}

fn proyecto(o: &Orden) -> Result<Proyecto, Error> {
    let p = Proyecto { proyecto: o.paquete.clone(), version: o.hasta.clone().unwrap_or_default(), msi: o.instalador.as_deref() == Some("github_msi") };
    if p.valido() { Ok(p) } else { Err(Error::new(Clase::Definitivo, Aviso::new("paquete_no_valido"))) }
}

impl Instalador for Github {
    fn descargar(&self, o: &Orden, cancelar: &Cancelacion, progreso: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        let p = proyecto(o)?;
        let cancelado = || cancelar.cancelado();
        if o.ambito == Ambito::Equipo {
            let a = self.auxiliar.as_ref().map_err(sin_permisos)?;
            return a.pedir(Operacion::GithubDescargar(p), progreso, &cancelado).map(|h| avisos(h.avisos)).map_err(de_descarga);
        }
        let carpeta = self.temporal.join(format!("github-{}", p.proyecto.replace('/', "-")));
        let b = instalar::github::descargar(&p, &carpeta, &cancelado).map_err(de_descarga)?;
        let r = if b.firmado { vec![] } else { vec![Aviso::new("github_sin_firma")] };
        self.bajados.lock().unwrap().insert(o.id.clone(), b);
        Ok(r)
    }

    fn instalar(&self, o: &Orden, progreso: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        if previo::msi_ocupado() {
            return Err(Error::new(Clase::Ocupado, Aviso::new("otra_instalacion")));
        }
        let p = proyecto(o)?;
        let h = if o.ambito == Ambito::Equipo {
            self.auxiliar.as_ref().map_err(sin_permisos)?.pedir(Operacion::GithubInstalar(p), progreso, &|| false)?
        } else {
            let b = self.bajados.lock().unwrap().get(&o.id).cloned().ok_or_else(|| Error::new(Clase::Definitivo, Aviso::new("sin_descarga")))?;
            instalar::github::instalar(&b)?
        };
        Ok(Instalacion { reinicio: h.reinicio, avisos: avisos(h.avisos), atencion: None })
    }

    fn real(&self, o: &Orden) -> Real {
        real(o)
    }
}

/// La versión que dice ahora Windows. Un MSI nuevo puede cambiar su clave: entonces vale el mismo
/// nombre, sin contar los números, si solo hay uno así.
pub fn real(o: &Orden) -> Real {
    let todos = crate::inventario::registro::leer(&Default::default(), &mut Default::default());
    let sin_numeros = |n: &str| n.chars().filter(|c| !c.is_ascii_digit() && *c != '.').collect::<String>().trim().to_lowercase();
    let por_clave = o.clave_instalado.as_ref().and_then(|c| todos.iter().find(|i| &i.clave == c));
    let mismo = || {
        let v: Vec<_> = todos.iter().filter(|i| sin_numeros(&i.nombre) == sin_numeros(&o.nombre)).collect();
        (v.len() == 1).then(|| v[0])
    };
    match por_clave.or_else(mismo).and_then(|i| i.version.clone()) {
        Some(v) => Real::Version(v),
        None => Real::Desconocido,
    }
}
