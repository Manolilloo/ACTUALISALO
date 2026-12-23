//! Abre el proceso con permisos de administrador y habla con él. Un solo aviso de UAC por lote.

use crate::modelo::Aviso;
use instalar::protocolo::*;
use instalar::{Clase, Fallo, Hecho};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::os::windows::io::FromRawHandle;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, Owned, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, SW_HIDE};

const EJECUTABLE: &str = "actualisalo-auxiliar.exe";
const CONEXION: Duration = Duration::from_secs(20);

type Pendientes = Arc<Mutex<Option<HashMap<u32, Sender<Contenido>>>>>;

pub struct Auxiliar {
    peticiones: Mutex<File>,
    pendientes: Pendientes,
    n: AtomicU32,
}

/// ¿Sigue trabajando un auxiliar, quizá de una ACTUALISALO que se cerró a medias?
pub fn trabajando() -> bool {
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!(r"Global\ACTUALISALO-auxiliar")) {
            Ok(m) => {
                drop(Owned::new(m));
                true
            }
            // Si existe pero no deja mirarlo, también cuenta.
            Err(e) => e.code() != ERROR_FILE_NOT_FOUND.to_hresult(),
        }
    }
}

impl Auxiliar {
    /// Muestra el aviso de administrador y espera a que el auxiliar conecte.
    pub fn abrir() -> Result<Self, Aviso> {
        let mal = |e: windows::core::Error| Aviso::con("auxiliar_no_arranca", crate::util::texto_de_error(&e));
        let canal = format!("{:032x}", GUID::new().map_err(mal)?.to_u128());
        let p = tuberia(&canal, "p", PIPE_ACCESS_OUTBOUND).map_err(mal)?;
        // Aquí solo se lee, pero cambiarle el modo exige permiso de escritura.
        let r = tuberia(&canal, "r", PIPE_ACCESS_DUPLEX).map_err(mal)?;
        let proceso = lanzar(&canal)?;
        let limite = Instant::now() + CONEXION;
        esperar(&p, &proceso, limite)?;
        esperar(&r, &proceso, limite)?;
        let en_archivo = |mut h: Owned<HANDLE>| unsafe {
            let crudo = std::mem::take(&mut *h);
            std::mem::forget(h);
            File::from_raw_handle(crudo.0)
        };
        Ok(Self::con_tuberias(en_archivo(p), en_archivo(r)))
    }

    /// Las pruebas ponen aquí su propio auxiliar.
    pub fn con_tuberias(peticiones: File, respuestas: File) -> Self {
        let pendientes: Pendientes = Arc::new(Mutex::new(Some(HashMap::new())));
        let suyos = pendientes.clone();
        std::thread::spawn(move || {
            let mut lector = BufReader::new(respuestas);
            while let Ok(Some(l)) = leer_linea(&mut lector) {
                let Ok(m) = serde_json::from_slice::<Mensaje>(&l) else { break };
                let mut p = suyos.lock().unwrap();
                let Some(p) = p.as_mut() else { break };
                let ultimo = !matches!(m.contenido, Contenido::Progreso(_));
                if let Some(tx) = p.get(&m.n) {
                    let _ = tx.send(m.contenido);
                }
                if ultimo {
                    p.remove(&m.n);
                }
            }
            // Canal cerrado: quien esperaba se entera al desaparecer su emisor.
            *suyos.lock().unwrap() = None;
        });
        Self { peticiones: Mutex::new(peticiones), pendientes, n: AtomicU32::new(1) }
    }

    fn mandar(&self, hacer: Operacion) -> Option<Receiver<Contenido>> {
        let (tx, rx) = channel();
        let n = self.n.fetch_add(1, SeqCst);
        self.pendientes.lock().unwrap().as_mut()?.insert(n, tx);
        escribir(&mut *self.peticiones.lock().unwrap(), &Peticion { n, hacer }).ok()?;
        Some(rx)
    }

    /// Espera el resultado. Si el auxiliar desaparece, no se sabe qué ha pasado: `Incierto`.
    pub fn pedir(&self, hacer: Operacion, progreso: &dyn Fn(u8), cancelado: &dyn Fn() -> bool) -> Result<Hecho, Fallo> {
        let perdido = || Fallo::new(Clase::Incierto, "auxiliar_perdido");
        let rx = self.mandar(hacer).ok_or_else(perdido)?;
        let mut avisado = false;
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Contenido::Progreso(p)) => progreso(p),
                Ok(Contenido::Bien(h)) => return Ok(h),
                Ok(Contenido::Mal(f)) => return Err(f),
                Err(RecvTimeoutError::Disconnected) => return Err(perdido()),
                Err(RecvTimeoutError::Timeout) if !avisado && cancelado() => {
                    avisado = true;
                    self.mandar(Operacion::CancelarDescargas {});
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

impl Drop for Auxiliar {
    fn drop(&mut self) {
        self.mandar(Operacion::Terminar {});
    }
}

fn tuberia(canal: &str, sentido: &str, modo: FILE_FLAGS_AND_ATTRIBUTES) -> windows::core::Result<Owned<HANDLE>> {
    unsafe {
        // Solo el propio usuario y los administradores.
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("D:P(A;;GA;;;OW)(A;;GA;;;BA)"), SDDL_REVISION_1, &mut sd, None)?;
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
        let h = CreateNamedPipeW(
            &HSTRING::from(format!(r"\\.\pipe\actualisalo-{canal}-{sentido}")),
            modo | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65_536,
            65_536,
            0,
            Some(&sa),
        );
        let error = windows::core::Error::from_thread();
        LocalFree(Some(HLOCAL(sd.0)));
        if h.is_invalid() { Err(error) } else { Ok(Owned::new(h)) }
    }
}

fn lanzar(canal: &str) -> Result<Owned<HANDLE>, Aviso> {
    let falta = || Aviso::new("auxiliar_ausente");
    let ruta = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(EJECUTABLE))).filter(|p| p.is_file()).ok_or_else(falta)?;
    let _com = crate::util::Com::iniciar();
    let ruta = HSTRING::from(ruta.as_os_str());
    let argumentos = HSTRING::from(format!("--canal {canal} --padre {}", std::process::id()));
    unsafe {
        // Con nuestra ventana delante, el aviso también sale delante.
        let (mut ventana, mut dueno) = (GetForegroundWindow(), 0);
        GetWindowThreadProcessId(ventana, Some(&mut dueno));
        if dueno != std::process::id() {
            ventana = Default::default();
        }
        let mut s = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            hwnd: ventana,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(ruta.as_ptr()),
            lpParameters: PCWSTR(argumentos.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        match ShellExecuteExW(&mut s) {
            Ok(()) if !s.hProcess.is_invalid() => Ok(Owned::new(s.hProcess)),
            Ok(()) => Err(falta()),
            // «No», cerrar el aviso o dejarlo caducar.
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Err(Aviso::new("uac_cancelado")),
            Err(e) => Err(Aviso::con("auxiliar_no_arranca", crate::util::texto_de_error(&e))),
        }
    }
}

/// Espera la conexión y comprueba que quien conecta es el proceso que se acaba de abrir.
fn esperar(tuberia: &Owned<HANDLE>, proceso: &Owned<HANDLE>, limite: Instant) -> Result<(), Aviso> {
    unsafe {
        loop {
            match ConnectNamedPipe(**tuberia, None) {
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => break,
                _ => {}
            }
            let mut codigo = 0;
            if GetExitCodeProcess(**proceso, &mut codigo).is_ok() && codigo != STILL_ACTIVE.0 as u32 {
                return Err(if codigo == 3 { Aviso::new("auxiliar_ocupado") } else { Aviso::con("auxiliar_no_arranca", codigo.to_string()) });
            }
            if Instant::now() > limite {
                return Err(Aviso::con("auxiliar_no_arranca", "conexión"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut pid = 0;
        let bien = GetNamedPipeClientProcessId(**tuberia, &mut pid).is_ok() && pid != 0 && pid == GetProcessId(**proceso);
        if !bien {
            return Err(Aviso::con("auxiliar_no_arranca", "identidad"));
        }
        let modo = PIPE_READMODE_BYTE | PIPE_WAIT;
        SetNamedPipeHandleState(**tuberia, Some(&modo), None, None).map_err(|e| Aviso::con("auxiliar_no_arranca", crate::util::texto_de_error(&e)))
    }
}
