//! Punto de restauración. Windows puede omitirlo si hay otro reciente y aun así decir que ha ido bien,
//! así que se comprueba que exista uno de las últimas 24 horas.

use instalar::{Clase, Fallo, Hecho};
use windows::core::{w, Result, BSTR};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Com::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Time::FileTimeToSystemTime;
use windows::Win32::System::Variant::{VARIANT, VT_BSTR};
use windows::Win32::System::Wmi::*;

const BEGIN_SYSTEM_CHANGE: i32 = 100;
const MODIFY_SETTINGS: i32 = 12;

pub fn crear() -> std::result::Result<Hecho, Fallo> {
    let fallo = |codigo: String| Fallo::con(Clase::Definitivo, "sin_punto", codigo);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let r = (|| -> Result<(i32, bool)> {
            let wmi = conectar()?;
            let codigo = pedir(&wmi)?;
            // Tarda unos segundos en aparecer en la lista.
            let intentos = if codigo == 0 { 30 } else { 1 };
            for n in 0..intentos {
                if n > 0 {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                if hay_reciente(&wmi)? {
                    return Ok((codigo, true));
                }
            }
            Ok((codigo, false))
        })();
        match r {
            Ok((_, true)) => Ok(Hecho::default()),
            Ok((codigo, false)) => Err(fallo(codigo.to_string())),
            Err(e) => Err(fallo(format!("0x{:08X}", e.code().0))),
        }
    }
}

unsafe fn conectar() -> Result<IWbemServices> {
    let l: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
    let s = l.ConnectServer(&BSTR::from(r"root\default"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
    CoSetProxyBlanket(&s, 10, 0, None, RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
    Ok(s)
}

unsafe fn pedir(wmi: &IWbemServices) -> Result<i32> {
    let mut clase = None;
    wmi.GetObject(&BSTR::from("SystemRestore"), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut clase), None)?;
    let clase = clase.ok_or_else(windows::core::Error::empty)?;
    let mut firma = None;
    clase.GetMethod(w!("CreateRestorePoint"), 0, &mut firma, std::ptr::null_mut())?;
    let entrada = firma.ok_or_else(windows::core::Error::empty)?.SpawnInstance(0)?;
    entrada.Put(w!("Description"), 0, &VARIANT::from(BSTR::from("Antes de actualizar con ACTUALISALO")), 0)?;
    entrada.Put(w!("RestorePointType"), 0, &VARIANT::from(MODIFY_SETTINGS), 0)?;
    entrada.Put(w!("EventType"), 0, &VARIANT::from(BEGIN_SYSTEM_CHANGE), 0)?;
    let mut salida = None;
    wmi.ExecMethod(&BSTR::from("SystemRestore"), &BSTR::from("CreateRestorePoint"), WBEM_GENERIC_FLAG_TYPE(0), None, &entrada, Some(&mut salida), None)?;
    let mut v = VARIANT::default();
    salida.ok_or_else(windows::core::Error::empty)?.Get(w!("ReturnValue"), 0, &mut v, None, None)?;
    i32::try_from(&v)
}

unsafe fn hay_reciente(wmi: &IWbemServices) -> Result<bool> {
    let lista = wmi.ExecQuery(&BSTR::from("WQL"), &BSTR::from("SELECT CreationTime FROM SystemRestore"), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
    let desde = hace_un_dia()?;
    loop {
        let (mut o, mut n) = ([None], 0);
        lista.Next(30_000, &mut o, &mut n).ok()?;
        let Some(o) = o[0].take().filter(|_| n == 1) else { return Ok(false) };
        let mut v = VARIANT::default();
        o.Get(w!("CreationTime"), 0, &mut v, None, None)?;
        // `aaaammddHHMMSS.ffffff-000`, en hora universal: se compara como texto.
        let campo = &v.Anonymous.Anonymous;
        if campo.vt == VT_BSTR && String::from_utf16_lossy(&campo.Anonymous.bstrVal).get(..14).is_some_and(|t| t >= desde.as_str()) {
            return Ok(true);
        }
    }
}

unsafe fn hace_un_dia() -> Result<String> {
    let f = GetSystemTimeAsFileTime();
    let t = (((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) - 86_400 * 10_000_000;
    let mut s = SYSTEMTIME::default();
    FileTimeToSystemTime(&FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, &mut s)?;
    Ok(format!("{:04}{:02}{:02}{:02}{:02}{:02}", s.wYear, s.wMonth, s.wDay, s.wHour, s.wMinute, s.wSecond))
}
