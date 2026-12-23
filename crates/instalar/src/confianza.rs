//! Comprobación de un archivo ya colocado donde nadie más puede cambiarlo: hash y firma.

use crate::{Clase, Fallo};
use std::fs::File;
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Security::WinTrust::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Firma {
    Valida,
    Ausente,
    /// Manipulada, caducada sin sello de tiempo, revocada o de alguien en quien Windows no confía.
    Invalida(i32),
}

/// SHA-256 en minúsculas.
pub fn sha256(f: &mut File) -> std::io::Result<String> {
    let mal = |_| std::io::Error::other("CNG");
    unsafe {
        let mut h = BCRYPT_HASH_HANDLE::default();
        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0).ok().map_err(mal)?;
        let mut bloque = vec![0u8; 1 << 20];
        let r = (|| loop {
            let n = f.read(&mut bloque)?;
            if n == 0 {
                let mut s = [0u8; 32];
                BCryptFinishHash(h, &mut s, 0).ok().map_err(mal)?;
                return Ok(s.iter().map(|b| format!("{b:02x}")).collect());
            }
            BCryptHashData(h, &bloque[..n], 0).ok().map_err(mal)?;
        })();
        let _ = BCryptDestroyHash(h);
        r
    }
}

/// Authenticode, sin preguntar nada al usuario.
pub fn firma(ruta: &Path, f: &File) -> Firma {
    let r = comprobar(ruta, f, WTD_REVOKE_WHOLECHAIN);
    match r as u32 {
        // No se ha podido consultar la revocación: se decide con lo demás.
        0x8009_2012 | 0x8009_2013 | 0x800B_010E => clasificar(comprobar(ruta, f, WTD_REVOKE_NONE)),
        _ => clasificar(r),
    }
}

fn clasificar(r: i32) -> Firma {
    match r as u32 {
        0 => Firma::Valida,
        // Sin firma, o un tipo de archivo que no puede llevarla, como un ZIP.
        0x800B_0100 | 0x800B_0003 | 0x800B_0001 => Firma::Ausente,
        _ => Firma::Invalida(r),
    }
}

fn comprobar(ruta: &Path, f: &File, revocacion: WINTRUST_DATA_REVOCATION_CHECKS) -> i32 {
    let ruta = HSTRING::from(ruta.as_os_str());
    let mut archivo = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(ruta.as_ptr()),
        hFile: HANDLE(f.as_raw_handle()),
        ..Default::default()
    };
    let mut datos = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: revocacion,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut archivo },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut accion = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let nadie = HWND(-1isize as _);
    unsafe {
        let r = WinVerifyTrust(nadie, &mut accion, &mut datos as *mut _ as _);
        datos.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(nadie, &mut accion, &mut datos as *mut _ as _);
        r
    }
}

/// Bloquea si el hash no coincide o la firma es inválida. `true` si además está firmado.
pub fn exigir(ruta: &Path, esperado: &str) -> Result<bool, Fallo> {
    let ilegible = |_| Fallo::new(Clase::Definitivo, "descarga_ilegible");
    let mut f = File::open(ruta).map_err(ilegible)?;
    if esperado.len() != 64 || !sha256(&mut f).map_err(ilegible)?.eq_ignore_ascii_case(esperado) {
        return Err(Fallo::new(Clase::Definitivo, "hash_incorrecto"));
    }
    match firma(ruta, &f) {
        Firma::Valida => Ok(true),
        Firma::Ausente => Ok(false),
        Firma::Invalida(c) => Err(Fallo::con(Clase::Definitivo, "firma_invalida", format!("0x{c:08X}"))),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    struct Archivo(std::path::PathBuf);
    impl Drop for Archivo {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    fn archivo(nombre: &str, datos: &[u8]) -> Archivo {
        let p = std::env::temp_dir().join(format!("actualisalo-firma-{}-{nombre}", std::process::id()));
        std::fs::write(&p, datos).unwrap();
        Archivo(p)
    }

    #[test]
    fn hash_conocido() {
        let a = archivo("abc.txt", b"abc");
        assert_eq!(sha256(&mut File::open(&a.0).unwrap()).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(exigir(&a.0, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"), Ok(false));
        assert_eq!(exigir(&a.0, &"0".repeat(64)).unwrap_err().codigo, "hash_incorrecto");
        assert_eq!(exigir(&a.0, "").unwrap_err().codigo, "hash_incorrecto");
    }

    /// Edge trae firma incrustada y está en cualquier Windows 11.
    #[test]
    fn una_firma_manipulada_bloquea() {
        let original = Path::new(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe");
        let Ok(mut datos) = std::fs::read(original) else { return };
        assert_eq!(firma(original, &File::open(original).unwrap()), Firma::Valida);
        let medio = datos.len() / 2;
        datos[medio] ^= 0xff;
        let a = archivo("tocado.exe", &datos);
        assert!(matches!(firma(&a.0, &File::open(&a.0).unwrap()), Firma::Invalida(_)));
        let h = sha256(&mut File::open(&a.0).unwrap()).unwrap();
        assert_eq!(exigir(&a.0, &h).unwrap_err().codigo, "firma_invalida");
    }
}
