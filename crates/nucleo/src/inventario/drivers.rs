//! Drivers registrados por Windows. Se leen del registro porque WMI tarda varios segundos.

use super::Cache;
use crate::modelo::*;
use crate::util::Clave;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY};

/// Clase de adaptadores de pantalla.
pub const PANTALLA: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";

pub fn leer(anterior: &Cache, cache: &mut Cache) -> Vec<Instalado> {
    let mut v = vec![];
    let Some(raiz) = Clave::abrir(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Class", KEY_WOW64_64KEY) else { return v };
    for (clase, _) in raiz.subclaves() {
        let Some(k) = raiz.sub(&clase) else { continue };
        for (n, marca) in k.subclaves() {
            if n.len() != 4 || !n.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let clave = format!("driver:{}\\{n}", clase.to_lowercase());
            if let Some((m, i)) = anterior.get(&clave) {
                if *m == marca {
                    cache.insert(clave, (marca, i.clone()));
                    v.push(i.clone());
                    continue;
                }
            }
            let Some(s) = k.sub(&n) else { continue };
            let (Some(nombre), Some(version)) = (s.texto("DriverDesc"), s.texto("DriverVersion")) else { continue };
            let fabricante = s.texto("ProviderName");
            // Los de Microsoft llegan con el propio Windows.
            let de_windows = fabricante.as_deref().is_none_or(|f| f.eq_ignore_ascii_case("microsoft"));
            let i = Instalado {
                clave: clave.clone(),
                nombre,
                version: Some(version),
                version_del_ejecutable: false,
                fabricante,
                origen: Origen::Driver,
                ambito: Ambito::Equipo,
                gestor: Gestor::Instalador,
                codigo: None,
                familia: s.texto("MatchingDeviceId").map(|h| h.to_lowercase()),
                oculto: de_windows.then_some(MotivoOculto::ComponenteSistema),
                duplicados: vec![],
            };
            cache.insert(clave, (marca, i.clone()));
            v.push(i);
        }
    }
    v
}
