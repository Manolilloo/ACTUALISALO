//! Dos tuberías, una por sentido, creadas por ACTUALISALO con un nombre al azar. El auxiliar comprueba
//! que al otro lado está precisamente el proceso que lo abrió.

use instalar::protocolo::{escribir, Mensaje};
use std::fs::File;
use std::io::BufReader;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use windows::core::{w, Owned};
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows::Win32::System::Threading::*;

pub struct Salida {
    tuberia: Mutex<File>,
    rota: AtomicBool,
}

impl Salida {
    pub fn enviar(&self, m: &Mensaje) {
        let mut t = self.tuberia.lock().unwrap_or_else(|e| e.into_inner());
        if escribir(&mut *t, m).is_err() {
            self.rota.store(true, SeqCst);
        }
    }
    pub fn rota(&self) -> bool {
        self.rota.load(SeqCst)
    }
}

pub fn conectar(canal: &str, padre: u32) -> Option<(BufReader<File>, Salida)> {
    let abrir = |sentido: &str, escritura: bool| -> Option<File> {
        // El servidor solo puede saber quién somos: nunca actuar en nuestro nombre.
        const SQOS_IDENTIFICAR: u32 = 0x0010_0000 | 0x0001_0000;
        let f = std::fs::OpenOptions::new()
            .read(!escritura)
            .write(escritura)
            .security_qos_flags(SQOS_IDENTIFICAR)
            .open(format!(r"\\.\pipe\actualisalo-{canal}-{sentido}"))
            .ok()?;
        let mut pid = 0;
        unsafe { GetNamedPipeServerProcessId(HANDLE(f.as_raw_handle()), &mut pid) }.ok()?;
        (pid == padre && hermano(padre)).then_some(f)
    };
    let entrada = abrir("p", false)?;
    let salida = abrir("r", true)?;
    Some((BufReader::new(entrada), Salida { tuberia: Mutex::new(salida), rota: AtomicBool::new(false) }))
}

fn proceso(pid: u32) -> Option<Owned<HANDLE>> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().map(|h| Owned::new(h)) }
}

/// ¿El otro proceso es un ejecutable de esta misma carpeta?
fn hermano(pid: u32) -> bool {
    let ruta = || -> Option<std::path::PathBuf> {
        let p = proceso(pid)?;
        let (mut b, mut n) = ([0u16; 1024], 1024u32);
        unsafe { QueryFullProcessImageNameW(*p, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n).ok()? };
        Some(String::from_utf16_lossy(&b[..n as usize]).into())
    };
    let carpeta = |p: &Path| p.parent().and_then(|p| p.canonicalize().ok());
    match (ruta(), std::env::current_exe()) {
        (Some(a), Ok(b)) => carpeta(&a).is_some() && carpeta(&a) == carpeta(&b),
        _ => false,
    }
}

/// ¿El UAC se ha aceptado con la misma cuenta que usa ACTUALISALO?
pub fn mismo_usuario(pid: u32) -> bool {
    fn usuario(p: HANDLE) -> Option<Vec<u8>> {
        unsafe {
            let mut t = HANDLE::default();
            OpenProcessToken(p, TOKEN_QUERY, &mut t).ok()?;
            let t = Owned::new(t);
            let mut b = vec![0u64; 32];
            let mut n = 0;
            GetTokenInformation(*t, TokenUser, Some(b.as_mut_ptr() as _), 256, &mut n).ok()?;
            let sid = (*(b.as_ptr() as *const TOKEN_USER)).User.Sid;
            Some(std::slice::from_raw_parts(sid.0 as *const u8, GetLengthSid(sid) as usize).to_vec())
        }
    }
    let otro = proceso(pid).and_then(|p| usuario(*p));
    otro.is_some() && otro == usuario(unsafe { GetCurrentProcess() })
}

/// Un solo auxiliar a la vez. ACTUALISALO lo mira al abrir para saber si aún hay algo terminando.
pub struct Unico(#[allow(dead_code)] Owned<HANDLE>);

impl Unico {
    pub fn tomar() -> Option<Self> {
        unsafe {
            let m = CreateMutexW(None, false, w!(r"Global\ACTUALISALO-auxiliar")).ok()?;
            let ya = GetLastError() == ERROR_ALREADY_EXISTS;
            let m = Owned::new(m);
            (!ya).then_some(Self(m))
        }
    }
}
