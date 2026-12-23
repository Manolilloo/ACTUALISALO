//! Lo que se mira antes de empezar. Solo consulta.

use super::Orden;
use crate::modelo::Aviso;
use crate::util::{ruta_local, Clave};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, Owned, BOOL, HSTRING, PWSTR};
use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkCostType, NetworkInformation};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, GW_OWNER, WM_CLOSE};

const ESPACIO_MINIMO: u64 = 5 << 30;

/// Ante la duda, sí.
pub fn hay_internet() -> bool {
    match NetworkInformation::GetInternetConnectionProfile() {
        Ok(p) => p.GetNetworkConnectivityLevel().map_or(true, |n| n == NetworkConnectivityLevel::InternetAccess),
        Err(e) => e.code().is_err(),
    }
}

/// Cosas que conviene saber antes de aceptar.
pub fn avisos() -> Vec<Aviso> {
    let mut v = vec![];
    if reinicio_pendiente() {
        v.push(Aviso::new("previo_reinicio"));
    }
    if let Some(e) = espacio_libre().filter(|e| *e < ESPACIO_MINIMO) {
        v.push(Aviso::con("previo_espacio", crate::textos::tamano(e)));
    }
    if red_de_pago() {
        v.push(Aviso::new("previo_red"));
    }
    if msi_ocupado() {
        v.push(Aviso::new("previo_otra_instalacion"));
    }
    if pantalla_completa() {
        v.push(Aviso::new("previo_pantalla_completa"));
    }
    v
}

pub fn reinicio_pendiente() -> bool {
    [r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending", r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired"]
        .iter()
        .any(|r| Clave::abrir(HKEY_LOCAL_MACHINE, r, KEY_WOW64_64KEY).is_some())
}

fn espacio_libre() -> Option<u64> {
    let raiz = format!(r"{}\", std::env::var("SystemDrive").ok()?);
    let mut n = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(raiz), Some(&mut n), None, None) }.ok()?;
    Some(n)
}

pub fn red_de_pago() -> bool {
    NetworkInformation::GetInternetConnectionProfile()
        .and_then(|p| p.GetConnectionCost())
        .and_then(|c| c.NetworkCostType())
        .is_ok_and(|t| t != NetworkCostType::Unrestricted && t != NetworkCostType::Unknown)
}

/// Windows Installer solo tiene este objeto mientras instala algo.
pub fn msi_ocupado() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!(r"Global\_MSIExecute")).map(|m| drop(Owned::new(m))).is_ok() }
}

fn pantalla_completa() -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|e| e == QUNS_RUNNING_D3D_FULL_SCREEN || e == QUNS_PRESENTATION_MODE)
}

/// Cuándo se encendió Windows, en segundos Unix.
pub fn arranque() -> i64 {
    crate::util::ahora() - (unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000) as i64
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Abierta {
    pub id: String,
    pub nombre: String,
    pub procesos: Vec<String>,
    /// La Store la cerraría y la volvería a abrir por su cuenta.
    pub se_cierra: bool,
}

/// Apps del lote con algún proceso abierto. Nunca se cierra ninguna sin permiso.
pub fn abiertas(ordenes: &[Orden]) -> Vec<Abierta> {
    let procesos = procesos();
    ordenes
        .iter()
        .filter_map(|o| {
            let sitio = Sitio::de(o)?;
            let mut p: Vec<String> = procesos.iter().filter(|(_, p)| sitio.contiene(p)).filter_map(|(_, p)| Some(p.file_name()?.to_string_lossy().into_owned())).collect();
            p.sort();
            p.dedup();
            (!p.is_empty()).then(|| Abierta { id: o.id.clone(), nombre: o.nombre.clone(), procesos: p, se_cierra: matches!(sitio, Sitio::Familia(_)) })
        })
        .collect()
}

/// Dónde están los programas de una orden.
enum Sitio {
    Carpeta(PathBuf),
    Familia(String),
}

impl Sitio {
    fn de(o: &Orden) -> Option<Self> {
        let clave = o.clave_instalado.as_deref()?;
        carpeta_de(clave).map(Self::Carpeta).or_else(|| clave.strip_prefix("appx:").and_then(familia_de_paquete).map(Self::Familia))
    }
    fn contiene(&self, p: &Path) -> bool {
        match self {
            Self::Carpeta(c) => dentro(p, c),
            Self::Familia(f) => familia_de_ruta(p).as_ref() == Some(f),
        }
    }
}

/// Ventanas a la vista de los programas de esas órdenes. Nunca la de ACTUALISALO.
fn ventanas(sitios: &[Sitio]) -> Vec<HWND> {
    unsafe extern "system" fn apuntar(h: HWND, v: LPARAM) -> BOOL {
        let v = unsafe { &mut *(v.0 as *mut Vec<(HWND, u32)>) };
        let mut pid = 0;
        // Las que tienen dueña se cierran con ella.
        if unsafe { IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).map_or(true, |d| d.is_invalid()) && GetWindowThreadProcessId(h, Some(&mut pid)) != 0 } {
            v.push((h, pid));
        }
        true.into()
    }
    let suyos: std::collections::HashSet<u32> = procesos().into_iter().filter(|(pid, p)| *pid != std::process::id() && sitios.iter().any(|s| s.contiene(p))).map(|(pid, _)| pid).collect();
    let mut v: Vec<(HWND, u32)> = vec![];
    if !suyos.is_empty() {
        let _ = unsafe { EnumWindows(Some(apuntar), LPARAM(&mut v as *mut _ as isize)) };
    }
    v.into_iter().filter(|(_, pid)| suyos.contains(pid)).map(|(h, _)| h).collect()
}

/// Pide a esas apps que se cierren, igual que al pulsar su X, y espera un poco. Nunca las fuerza: si una
/// pregunta si se guarda el trabajo, se queda abierta. Solo con el permiso del usuario.
pub fn pedir_cierre(ordenes: &[Orden], espera: Duration, cancelar: &dyn Fn() -> bool) {
    cerrar_en(&ordenes.iter().filter_map(Sitio::de).collect::<Vec<_>>(), espera, cancelar);
}

fn cerrar_en(sitios: &[Sitio], espera: Duration, cancelar: &dyn Fn() -> bool) {
    for h in ventanas(sitios) {
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    let fin = Instant::now() + espera;
    while Instant::now() < fin && !cancelar() && !ventanas(sitios).is_empty() {
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// ¿Sigue a la vista? Sin ventana solo queda su parte de fondo, y de esa se encarga el instalador.
pub fn a_la_vista(o: &Orden) -> bool {
    Sitio::de(o).is_some_and(|s| !ventanas(&[s]).is_empty())
}

/// `Nombre_versión_arquitectura_recurso_editor` → `nombre_editor`.
fn familia_de_paquete(completo: &str) -> Option<String> {
    let p: Vec<&str> = completo.split('_').collect();
    (p.len() == 5).then(|| format!("{}_{}", p[0], p[4]).to_lowercase())
}

fn familia_de_ruta(p: &Path) -> Option<String> {
    let mut partes = p.components().map(|c| c.as_os_str().to_string_lossy());
    partes.find(|c| c.eq_ignore_ascii_case("WindowsApps") || c.eq_ignore_ascii_case("SystemApps"))?;
    familia_de_paquete(&partes.next()?)
}

/// ¿Hay algún programa de esa carpeta en marcha?
pub fn abierto_en(carpeta: &Path) -> bool {
    procesos().iter().any(|(_, p)| dentro(p, carpeta))
}

/// ¿Hay otro proceso de ese mismo programa?
pub fn otro_abierto(programa: &Path) -> bool {
    procesos().iter().any(|(pid, p)| *pid != std::process::id() && dentro(p, programa))
}

pub fn winget_abierto() -> bool {
    procesos().iter().any(|(_, p)| {
        let p = p.to_string_lossy().to_lowercase();
        p.contains(r"\windowsapps\microsoft.desktopappinstaller_") && p.ends_with(r"\winget.exe")
    })
}

fn carpeta_de(clave: &str) -> Option<PathBuf> {
    if clave == crate::spicetify::CLAVE {
        // Lo que hay que cerrar para tocar Spicetify es Spotify.
        return Some(crate::spicetify::Rutas::del_equipo().spotify);
    }
    if clave == crate::flutter::CLAVE {
        return crate::flutter::localizar();
    }
    let (fuente, sub) = clave.split_once(':')?;
    let (raiz, vista) = match fuente {
        "hklm64" => (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        "hklm32" => (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        "hkcu" => (HKEY_CURRENT_USER, KEY_WOW64_64KEY),
        _ => return None,
    };
    let k = Clave::abrir(raiz, &format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{sub}"), vista)?;
    let instalada = k.texto("InstallLocation").and_then(|t| ruta_local(&t));
    let icono = || {
        let t = k.texto("DisplayIcon")?;
        let p = ruta_local(t.rsplit_once(',').map_or(t.as_str(), |(a, _)| a))?;
        Some(p.parent()?.to_path_buf())
    };
    instalada.filter(|p| propia(p)).or_else(|| icono().filter(|p| propia(p)))
}

/// Descarta carpetas comunes, donde habría procesos de otros programas.
pub fn propia(p: &Path) -> bool {
    let partes: Vec<String> = p.components().skip(2).map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    match partes.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] | ["program files" | "program files (x86)" | "programdata" | "users"] => false,
        ["windows", ..] => false,
        ["program files" | "program files (x86)", "common files"] | ["programdata", "package cache", ..] => false,
        ["users", _] | ["users", _, "appdata"] | ["users", _, "appdata", _] | ["users", _, "appdata", "local", "programs"] => false,
        _ => true,
    }
}

/// `C:\App` contiene `C:\App\x.exe`, pero no `C:\App2\x.exe`.
pub fn dentro(archivo: &Path, carpeta: &Path) -> bool {
    let n = |p: &Path| p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
    n(archivo).starts_with(&n(carpeta))
}

fn procesos() -> Vec<(u32, PathBuf)> {
    let mut v = vec![];
    unsafe {
        let Ok(foto) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return v };
        let foto = Owned::new(foto);
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut hay = Process32FirstW(*foto, &mut e).is_ok();
        while hay {
            if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
                let p = Owned::new(p);
                let (mut b, mut n) = ([0u16; 1024], 1024u32);
                if QueryFullProcessImageNameW(*p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok() {
                    v.push((e.th32ProcessID, String::from_utf16_lossy(&b[..n as usize]).into()));
                }
            }
            hay = Process32NextW(*foto, &mut e).is_ok();
        }
    }
    v
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Abre un programa de verdad: `APP_DE_PRUEBA`, en una carpeta solo suya. Se lanza a mano.
    #[test]
    #[ignore]
    fn cierra_una_app_abierta() {
        let app = PathBuf::from(std::env::var("APP_DE_PRUEBA").unwrap());
        let sitio = [Sitio::Carpeta(app.parent().unwrap().into())];
        let otra = [Sitio::Carpeta(app.parent().unwrap().join("otra"))];
        let mut hijo = std::process::Command::new(&app).spawn().unwrap();
        let fin = Instant::now() + Duration::from_secs(10);
        while ventanas(&sitio).is_empty() && Instant::now() < fin {
            std::thread::sleep(Duration::from_millis(100));
        }
        let (se_ve, ajena) = (!ventanas(&sitio).is_empty(), ventanas(&otra).len());
        cerrar_en(&otra, Duration::from_millis(300), &|| false);
        let sigue = hijo.try_wait().unwrap().is_none();
        cerrar_en(&sitio, Duration::from_secs(5), &|| false);
        std::thread::sleep(Duration::from_millis(500));
        let cerrada = hijo.try_wait().unwrap().is_some();
        let _ = hijo.kill();
        assert_eq!((se_ve, ajena, sigue, cerrada), (true, 0, true, true));
    }

    #[test]
    fn carpetas() {
        for buena in [r"C:\Program Files\7-Zip", r"C:\Users\x\AppData\Local\SumatraPDF", r"C:\Herramientas"] {
            assert!(propia(Path::new(buena)), "{buena}");
        }
        for mala in [r"C:\", r"C:\Windows\System32", r"C:\Program Files", r"C:\Program Files (x86)\Common Files", r"C:\Users\x\AppData\Local", r"C:\ProgramData\Package Cache\{a}"] {
            assert!(!propia(Path::new(mala)), "{mala}");
        }
        assert!(dentro(Path::new(r"c:\app\BIN\x.exe"), Path::new(r"C:\App\")));
        assert!(!dentro(Path::new(r"C:\App2\x.exe"), Path::new(r"C:\App")));
        let camara = r"C:\Program Files\WindowsApps\Microsoft.WindowsCamera_2023.2312.3.0_x64__8wekyb3d8bbwe\WindowsCamera.exe";
        assert_eq!(familia_de_ruta(Path::new(camara)).as_deref(), Some("microsoft.windowscamera_8wekyb3d8bbwe"));
    }
}
