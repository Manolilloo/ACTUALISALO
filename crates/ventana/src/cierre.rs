//! Winit tiene una ventana oculta propia para despertarse. Si otro programa le pide cerrarse (lo hacen
//! `taskkill` sin /F o algunos instaladores), Windows la destruye: la app deja de responder y se queda
//! abierta sin verse. Aquí esa petición se pasa a la ventana de verdad, que se cierra como con la X.

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetClassNameW, PostMessageW, WM_CLOSE};

const OCULTA: &str = "Winit Thread Event Target";
const VENTANA: &str = "Window Class";

/// Se llama con el bucle ya en marcha, desde su hilo.
pub fn proteger() {
    for h in de_la_clase(OCULTA) {
        unsafe {
            let _ = SetWindowSubclass(h, Some(desviar), 1, 0);
        }
    }
}

unsafe extern "system" fn desviar(h: HWND, mensaje: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if mensaje == WM_CLOSE {
        for v in de_la_clase(VENTANA) {
            let _ = unsafe { PostMessageW(Some(v), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        return LRESULT(0);
    }
    unsafe { DefSubclassProc(h, mensaje, w, l) }
}

/// Ventanas de este hilo con ese nombre de clase.
fn de_la_clase(clase: &str) -> Vec<HWND> {
    struct Busca<'a>(&'a str, Vec<HWND>);
    unsafe extern "system" fn una(h: HWND, l: LPARAM) -> BOOL {
        let b = unsafe { &mut *(l.0 as *mut Busca) };
        let mut nombre = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut nombre) }.max(0) as usize;
        if String::from_utf16_lossy(&nombre[..n]) == b.0 {
            b.1.push(h);
        }
        true.into()
    }
    let mut b = Busca(clase, vec![]);
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(una), LPARAM(&mut b as *mut Busca as isize));
    }
    b.1
}
