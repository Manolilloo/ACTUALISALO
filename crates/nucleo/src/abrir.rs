//! Botón «Abrir app». Lista cerrada de destinos: nunca se abre algo que venga de fuera.

use crate::modelo::{Aviso, Destino};
use std::path::PathBuf;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub const DRIVERS_NVIDIA: &str = "https://www.nvidia.com/drivers/";
/// «Invítame a un café», en el lateral. Solo se abre al pulsarlo.
pub const APOYAR: &str = "https://ko-fi.com/manolilloo";

/// Ruta de NVIDIA App si está instalada.
pub fn nvidia_app() -> Option<PathBuf> {
    let base = PathBuf::from(std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"))?);
    let p = base.join(r"NVIDIA Corporation\NVIDIA App\CEF\NVIDIA App.exe");
    p.is_file().then_some(p)
}

pub fn objetivo(d: Destino) -> String {
    match d {
        Destino::NvidiaApp => nvidia_app().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| DRIVERS_NVIDIA.into()),
        Destino::Store => "ms-windows-store://downloadsandupdates".into(),
        Destino::WindowsUpdate => "ms-settings:windowsupdate".into(),
        Destino::Icue => del_menu(d).unwrap_or_else(|| "https://www.corsair.com/us/en/s/downloads".into()),
        Destino::RazerSynapse => del_menu(d).unwrap_or_else(|| "https://www.razer.com/synapse-4".into()),
        // Es una app de la Store: su página tiene el botón de abrirla y el de actualizarla.
        Destino::MsiCenter => "ms-windows-store://pdp/?productid=9NVMNJCR03XV".into(),
    }
}

/// ¿El botón abre la app, o solo su página?
pub fn abre_la_app(d: Destino) -> bool {
    match d {
        Destino::NvidiaApp => nvidia_app().is_some(),
        Destino::Icue | Destino::RazerSynapse => del_menu(d).is_some(),
        _ => true,
    }
}

/// Su acceso directo del menú Inicio común, donde solo escriben los administradores.
fn del_menu(d: Destino) -> Option<String> {
    let nombres: &[&str] = match d {
        Destino::Icue => &["iCUE.lnk", "Corsair iCUE5 Software.lnk", "Corsair iCUE.lnk"],
        Destino::RazerSynapse => &["Razer Synapse.lnk", "Razer Synapse 4.lnk"],
        _ => return None,
    };
    let menu = PathBuf::from(std::env::var_os("ProgramData")?).join(r"Microsoft\Windows\Start Menu");
    acceso_directo(&menu, nombres).map(|p| p.to_string_lossy().into_owned())
}

/// Por su nombre exacto, hasta dos carpetas por debajo del menú: Razer lo pone en `Programs\Razer` e iCUE,
/// fuera de `Programs`, en `Corsair\iCUE`.
pub fn acceso_directo(menu: &std::path::Path, nombres: &[&str]) -> Option<PathBuf> {
    let dentro = |d: &std::path::Path| -> Vec<PathBuf> { std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect() };
    let es = |p: &PathBuf| p.is_file() && p.file_name().is_some_and(|n| nombres.iter().any(|x| n.to_string_lossy().eq_ignore_ascii_case(x)));
    let bajar = |v: &[PathBuf]| -> Vec<PathBuf> { v.iter().filter(|p| p.is_dir()).flat_map(|p| dentro(p)).collect() };
    let primeros = dentro(menu);
    let segundos = bajar(&primeros);
    let terceros = bajar(&segundos);
    primeros.into_iter().chain(segundos).chain(terceros).find(es)
}

pub fn abrir(d: Destino) -> Result<(), Aviso> {
    lanzar(&objetivo(d))
}

/// Enlaces de novedades: solo HTTPS y sin caracteres raros. Se abren en el navegador del usuario.
pub fn abrir_enlace(url: &str) -> Result<(), Aviso> {
    if !enlace_valido(url) {
        return Err(Aviso::new("enlace_no_valido"));
    }
    lanzar(url)
}

/// Abre una carpeta del equipo en el Explorador. No ejecuta nada de dentro.
pub fn abrir_carpeta(carpeta: &std::path::Path) -> Result<(), Aviso> {
    if !carpeta.is_dir() {
        return Err(Aviso::new("no_se_pudo_abrir"));
    }
    lanzar(&carpeta.to_string_lossy())
}

pub fn enlace_valido(url: &str) -> bool {
    url.len() < 2048
        && url.strip_prefix("https://").is_some_and(|r| r.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric))
        && url.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\'' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'|'))
}

fn lanzar(objetivo: &str) -> Result<(), Aviso> {
    let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(objetivo), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // ShellExecute devuelve más de 32 si ha ido bien.
    if r.0 as usize > 32 { Ok(()) } else { Err(Aviso::con("no_se_pudo_abrir", (r.0 as usize).to_string())) }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_enlaces_https() {
        assert!(enlace_valido("https://github.com/git-for-windows/git/releases/tag/v2.56.1.windows.2"));
        assert!(enlace_valido(APOYAR));
        for u in ["http://a.com", "file:///C:/x.exe", "https://", r"https://a\b", "https://a b", "javascript:1", r"C:\x.exe", "https://a\"b"] {
            assert!(!enlace_valido(u), "{u}");
        }
    }
}
