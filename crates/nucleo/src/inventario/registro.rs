//! Claves de desinstalación de HKLM (64 y 32 bits) y HKCU. Incluye lo instalado por MSI.

use super::Cache;
use crate::modelo::*;
use crate::util::{ruta_local, version_de_archivo, Clave};
use windows::Win32::System::Registry::*;

pub const RUTA: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

/// Valores de una entrada tal como están en el registro.
#[derive(Clone, Debug, Default)]
pub struct Cruda {
    pub nombre: Option<String>,
    pub version: Option<String>,
    pub fabricante: Option<String>,
    pub icono: Option<String>,
    pub componente_sistema: bool,
    pub padre: Option<String>,
    pub tipo_publicacion: Option<String>,
}

pub fn leer(anterior: &Cache, cache: &mut Cache) -> Vec<Instalado> {
    let mut v = vec![];
    for (raiz, vista, fuente, ambito) in [
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, "hklm64", Ambito::Equipo),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, "hklm32", Ambito::Equipo),
        (HKEY_CURRENT_USER, KEY_WOW64_64KEY, "hkcu", Ambito::Usuario),
    ] {
        let Some(k) = Clave::abrir(raiz, RUTA, vista) else { continue };
        for (nombre, marca) in k.subclaves() {
            let clave = format!("{fuente}:{}", nombre.to_lowercase());
            if let Some((m, i)) = anterior.get(&clave) {
                if *m == marca {
                    cache.insert(clave, (marca, i.clone()));
                    v.push(i.clone());
                    continue;
                }
            }
            let Some(s) = k.sub(&nombre) else { continue };
            let cruda = Cruda {
                nombre: s.texto("DisplayName"),
                version: s.texto("DisplayVersion"),
                fabricante: s.texto("Publisher"),
                icono: s.texto("DisplayIcon"),
                componente_sistema: s.numero("SystemComponent") == Some(1),
                padre: s.texto("ParentKeyName"),
                tipo_publicacion: s.texto("ReleaseType"),
            };
            let i = interpretar(&clave, &nombre, ambito, cruda, version_de_archivo);
            // Si la versión sale (o podría salir) del ejecutable, cambia sin tocar el registro.
            if i.version.is_some() && !i.version_del_ejecutable {
                cache.insert(clave, (marca, i.clone()));
            }
            v.push(i);
        }
    }
    v
}

pub fn interpretar(clave: &str, subclave: &str, ambito: Ambito, c: Cruda, version_exe: impl Fn(&std::path::Path) -> Option<String>) -> Instalado {
    let es_steam = subclave.strip_prefix("Steam App ").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
    let parche = c
        .tipo_publicacion
        .as_deref()
        .is_some_and(|t| ["update", "hotfix", "security update", "service pack", "update rollup"].contains(&t.to_lowercase().as_str()));
    let oculto = if c.nombre.is_none() {
        Some(MotivoOculto::SinNombre)
    } else if c.componente_sistema {
        Some(MotivoOculto::ComponenteSistema)
    } else if parche {
        Some(MotivoOculto::Parche)
    } else if c.padre.is_some() {
        Some(MotivoOculto::ParteDeOtro)
    } else if es_steam {
        Some(MotivoOculto::JuegoDeLauncher)
    } else {
        None
    };
    let del_exe = if c.version.is_none() && oculto.is_none_or(|m| m == MotivoOculto::JuegoDeLauncher) {
        ejecutable(&c).and_then(|p| version_exe(&p))
    } else {
        None
    };
    Instalado {
        clave: clave.into(),
        nombre: c.nombre.unwrap_or_else(|| subclave.into()),
        version_del_ejecutable: del_exe.is_some(),
        version: c.version.or(del_exe),
        fabricante: c.fabricante,
        origen: Origen::Registro,
        ambito,
        gestor: if es_steam { Gestor::Steam } else { Gestor::Instalador },
        codigo: Some(subclave.to_lowercase()),
        familia: None,
        oculto,
        duplicados: vec![],
    }
}

/// Ejecutable principal según el icono. Los desinstaladores no sirven: llevan su propia versión.
fn ejecutable(c: &Cruda) -> Option<std::path::PathBuf> {
    let (p, _) = partir_icono(c.icono.as_deref()?)?;
    (p.extension()?.eq_ignore_ascii_case("exe") && !es_instalador(&p)).then_some(p)
}

/// `"C:\App\app.exe",2` → el archivo y qué icono de los suyos.
pub fn partir_icono(texto: &str) -> Option<(std::path::PathBuf, i32)> {
    let texto = texto.trim();
    let (ruta, numero) = match texto.rsplit_once(',') {
        Some((a, n)) if n.trim().trim_start_matches('-').bytes().all(|b| b.is_ascii_digit()) => (a, n.trim().parse().unwrap_or(0)),
        _ => (texto, 0),
    };
    Some((ruta_local(ruta)?, numero))
}

pub fn es_instalador(ruta: &std::path::Path) -> bool {
    let archivo = ruta.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    ["unins", "setup", "install", "msiexec", "update"].iter().any(|x| archivo.contains(x))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn exe(icono: &str) -> Option<String> {
        ejecutable(&Cruda { icono: Some(icono.into()), ..Default::default() }).map(|p| p.to_string_lossy().into_owned())
    }

    #[test]
    fn encuentra_el_ejecutable() {
        assert_eq!(exe(r#""C:\Apps\OBS\obs64.exe",0"#).as_deref(), Some(r"C:\Apps\OBS\obs64.exe"));
        assert_eq!(exe(r"C:\Apps\x.exe,-101").as_deref(), Some(r"C:\Apps\x.exe"));
        for malo in [r"C:\Apps\x.ico", r"C:\Apps\unins000.exe", r"\\servidor\x\y.exe", "", r"C:\Apps\Uninstall.exe,0"] {
            assert!(exe(malo).is_none(), "{malo}");
        }
    }
}
