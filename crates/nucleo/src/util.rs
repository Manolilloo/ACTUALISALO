//! Utilidades pequeñas de Windows y de tiempo.

use std::path::{Path, PathBuf};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
use windows::Win32::System::Com::CoFreeUnusedLibrariesEx;
use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};

const EPOCA_WINDOWS: i64 = 11_644_473_600;

pub fn ahora() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn hora_local(unix: i64) -> Option<SYSTEMTIME> {
    let t = (unix.checked_add(EPOCA_WINDOWS)? as u64).checked_mul(10_000_000)?;
    let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(local)
}

/// `16/12/2026`
pub fn fecha(unix: i64) -> String {
    hora_local(unix).map(|t| format!("{:02}/{:02}/{}", t.wDay, t.wMonth, t.wYear)).unwrap_or_default()
}

/// `16/12/2026 20:41`
pub fn fecha_y_hora(unix: i64) -> String {
    hora_local(unix).map(|t| format!("{:02}/{:02}/{} {:02}:{:02}", t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute)).unwrap_or_default()
}

/// Segundos Unix de una fecha UTC.
pub fn unix_de(anio: u16, mes: u16, dia: u16) -> Option<i64> {
    let st = SYSTEMTIME { wYear: anio, wMonth: mes, wDay: dia, ..Default::default() };
    let mut ft = FILETIME::default();
    unsafe { SystemTimeToFileTime(&st, &mut ft).ok()? };
    Some((((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64) / 10_000_000 - EPOCA_WINDOWS)
}

/// `2026-11-12T17:03:47Z`, sin la hora.
pub fn unix_de_iso(s: &str) -> Option<i64> {
    let p: Vec<&str> = s.split_once('T')?.0.split('-').collect();
    let [a, m, d] = p[..] else { return None };
    unix_de(a.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
}

/// Carpeta local absoluta (`C:\...`). Descarta rutas de red: consultarlas podría enviar credenciales.
pub fn ruta_local(texto: &str) -> Option<PathBuf> {
    let t = texto.trim().trim_matches('"');
    let b = t.as_bytes();
    (b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')).then(|| PathBuf::from(t))
}

/// Versión numérica del recurso de un ejecutable. No lo ejecuta.
pub fn version_de_archivo(ruta: &Path) -> Option<String> {
    let r = HSTRING::from(ruta.as_os_str());
    unsafe {
        let n = GetFileVersionInfoSizeW(&r, None);
        if n == 0 {
            return None;
        }
        let mut datos = vec![0u8; n as usize];
        GetFileVersionInfoW(&r, None, n, datos.as_mut_ptr() as _).ok()?;
        let (mut p, mut tam) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(datos.as_ptr() as _, windows::core::w!("\\"), &mut p, &mut tam).as_bool() || (tam as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        let f = (p as *const VS_FIXEDFILEINFO).read_unaligned();
        let v = [f.dwFileVersionMS >> 16, f.dwFileVersionMS & 0xffff, f.dwFileVersionLS >> 16, f.dwFileVersionLS & 0xffff];
        (v != [0; 4]).then(|| v.map(|x| x.to_string()).join("."))
    }
}

/// Clave del registro abierta solo para lectura.
pub struct Clave(HKEY);

impl Clave {
    pub fn abrir(raiz: HKEY, ruta: &str, vista: REG_SAM_FLAGS) -> Option<Self> {
        let mut k = HKEY::default();
        unsafe { RegOpenKeyExW(raiz, &HSTRING::from(ruta), None, KEY_READ | vista, &mut k) }.ok().ok()?;
        Some(Self(k))
    }
    pub fn sub(&self, nombre: &str) -> Option<Self> {
        Self::abrir(self.0, nombre, REG_SAM_FLAGS(0))
    }
    /// Subclaves con la marca de tiempo de su último cambio.
    pub fn subclaves(&self) -> Vec<(String, u64)> {
        let mut v = vec![];
        for i in 0.. {
            let mut nombre = [0u16; 256];
            let (mut n, mut ft) = (256u32, FILETIME::default());
            let r = unsafe { RegEnumKeyExW(self.0, i, Some(PWSTR(nombre.as_mut_ptr())), &mut n, None, None, None, Some(&mut ft)) };
            if r.is_err() {
                break;
            }
            v.push((String::from_utf16_lossy(&nombre[..n as usize]), ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64));
        }
        v
    }
    pub fn texto(&self, nombre: &str) -> Option<String> {
        let nombre = HSTRING::from(nombre);
        let mut buf = vec![0u16; 512];
        loop {
            let mut cb = (buf.len() * 2) as u32;
            let r = unsafe { RegGetValueW(self.0, PCWSTR::null(), &nombre, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut cb)) };
            if r == windows::Win32::Foundation::ERROR_MORE_DATA && buf.len() < 65_536 {
                buf.resize(buf.len() * 4, 0);
                continue;
            }
            r.ok().ok()?;
            let s = String::from_utf16_lossy(&buf[..(cb as usize / 2).saturating_sub(1)]);
            let s = s.trim_matches(['\0', ' ']).to_string();
            return (!s.is_empty()).then_some(s);
        }
    }
    pub fn numero(&self, nombre: &str) -> Option<u32> {
        let (mut v, mut cb) = (0u32, 4u32);
        unsafe { RegGetValueW(self.0, PCWSTR::null(), &HSTRING::from(nombre), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut cb)) }.ok().ok()?;
        Some(v)
    }
}

impl Drop for Clave {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// COM en el hilo actual, multihilo.
pub struct Com;

impl Com {
    pub fn iniciar() -> Self {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        Self
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Com::CoUninitialize() }
    }
}

/// Devuelve a Windows la memoria que ha quedado libre tras un trabajo grande. Solo para el hilo de la ventana.
pub fn soltar_memoria() {
    // HEAP_OPTIMIZE_RESOURCES_INFORMATION: versión 1, sin opciones.
    let opciones = [1u32, 0];
    unsafe {
        CoFreeUnusedLibrariesEx(0, None);
        let _ = HeapSetInformation(None, HeapOptimizeResources, Some(opciones.as_ptr().cast()), size_of_val(&opciones));
    }
}

pub fn texto_de_error(e: &windows::core::Error) -> String {
    format!("0x{:08X}", e.code().0)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn fechas() {
        assert_eq!(unix_de(1970, 1, 1), Some(0));
        assert_eq!(unix_de(2026, 12, 1), Some(1_796_083_200));
        assert_eq!(fecha(1_796_083_200 + 43_200), "01/12/2026");
        assert_eq!(unix_de(2026, 13, 1), None);
        assert_eq!(fecha(i64::MAX), "");
    }

    #[test]
    fn no_consulta_rutas_de_red() {
        assert!(ruta_local(r#""C:\Archivos\app.exe""#).is_some());
        for r in [r"\\servidor\recurso\a.exe", r"relativa\a.exe", r"C:a.exe", "", r"\\?\C:\a"] {
            assert!(ruta_local(r).is_none(), "{r}");
        }
    }
}
