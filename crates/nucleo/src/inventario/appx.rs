//! Paquetes AppX/MSIX del usuario actual.

use super::Cache;
use crate::modelo::*;
use windows::core::{Result, HSTRING};
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::PackageManager;

pub fn leer(anterior: &Cache, cache: &mut Cache) -> Result<Vec<Instalado>> {
    let mut v = vec![];
    // Un SID vacío es el usuario actual y no necesita permisos.
    for p in PackageManager::new()?.FindPackagesByUserSecurityId(&HSTRING::new())? {
        let Ok(id) = p.Id() else { continue };
        // El nombre completo lleva versión y arquitectura: si cambia el paquete, cambia él.
        let clave = format!("appx:{}", id.FullName()?.to_string_lossy().to_lowercase());
        if let Some((m, i)) = anterior.get(&clave) {
            cache.insert(clave, (*m, i.clone()));
            v.push(i.clone());
            continue;
        }
        let firma = p.SignatureKind().unwrap_or(PackageSignatureKind::None);
        let oculto = if p.IsFramework().unwrap_or(false) || p.IsResourcePackage().unwrap_or(false) {
            Some(MotivoOculto::Framework)
        } else if firma == PackageSignatureKind::System {
            Some(MotivoOculto::ComponenteSistema)
        } else {
            None
        };
        let texto = |r: Result<HSTRING>| r.ok().map(|h| h.to_string_lossy()).filter(|s| !s.is_empty());
        let ver = id.Version()?;
        let i = Instalado {
            clave: clave.clone(),
            nombre: texto(p.DisplayName()).unwrap_or_else(|| id.Name().map(|n| n.to_string_lossy()).unwrap_or_default()),
            version: Some(format!("{}.{}.{}.{}", ver.Major, ver.Minor, ver.Build, ver.Revision)),
            version_del_ejecutable: false,
            fabricante: texto(p.PublisherDisplayName()),
            origen: Origen::Appx,
            ambito: Ambito::Usuario,
            gestor: if firma == PackageSignatureKind::Store { Gestor::Store } else { Gestor::Instalador },
            codigo: None,
            familia: Some(id.FamilyName()?.to_string_lossy().to_lowercase()),
            oculto,
            duplicados: vec![],
        };
        cache.insert(clave, (0, i.clone()));
        v.push(i);
    }
    Ok(v)
}
