//! La ventana no lleva el marco de Windows: estos son sus botones, el arrastre y los bordes.

use super::*;
use slint::winit_030::winit::window::ResizeDirection;
use slint::winit_030::WinitWindowAccessor;

pub fn conectar(v: &Ventana) {
    let w = v.as_weak();
    let con = move |f: &dyn Fn(&Ventana)| {
        if let Some(v) = w.upgrade() {
            f(&v);
        }
    };
    let c = con.clone();
    v.on_minimizar(move || c(&|v| v.window().set_minimized(true)));
    let c = con.clone();
    v.on_maximizar(move || {
        c(&|v| {
            let w = v.window();
            w.set_maximized(!w.is_maximized());
        })
    });
    let c = con.clone();
    // Como la X de Windows: pasa por `al_cerrar`, que no corta una instalación a medias.
    v.on_cerrar_ventana(move || c(&|v| v.window().dispatch_event(slint::platform::WindowEvent::CloseRequested)));
    let c = con.clone();
    v.on_arrastrar(move || {
        c(&|v| {
            v.window().with_winit_window(|w| w.drag_window().ok());
        })
    });
    let c = con.clone();
    v.on_redimensionar(move |hacia| {
        c(&|v| {
            use ResizeDirection::*;
            let d = [East, North, NorthEast, NorthWest, South, SouthEast, SouthWest, West][hacia.clamp(0, 7) as usize];
            v.window().with_winit_window(|w| w.drag_resize_window(d).ok());
        })
    });
    let c = con;
    v.on_tamano_cambiado(move || c(&|v| v.set_maximizada(v.window().is_maximized())));
}

/// Esquinas redondas, como las ventanas de Windows 11. En Windows 10 no hace nada.
/// Se llama en el primer dibujo: antes, la ventana de Windows aún no existe.
pub fn redondear(ventana: &slint::Window) {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    ventana.with_winit_window(|w| {
        if let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) {
            let esquina = DWMWCP_ROUND;
            // Si falla, se queda con esquinas rectas: no es grave.
            let _ = unsafe { DwmSetWindowAttribute(HWND(h.hwnd.get() as _), DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const esquina).cast(), size_of_val(&esquina) as u32) };
        }
    });
}

/// El icono en la barra de tareas y en Alt+Tab. Es el mismo recurso que lleva el programa.
pub fn poner_icono(ventana: &slint::Window) {
    use slint::winit_030::winit::platform::windows::{IconExtWindows, WindowExtWindows};
    use slint::winit_030::winit::window::Icon;
    ventana.with_winit_window(|w| {
        // Si falta, Windows pone el genérico: no es grave.
        if let Ok(i) = Icon::from_resource(1, None) {
            w.set_taskbar_icon(Some(i.clone()));
            w.set_window_icon(Some(i));
        }
    });
}

/// Que Windows dé por perdida la imagen de la ventana y la pida entera otra vez.
pub fn repintar(ventana: &slint::Window) {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::InvalidateRect;
    ventana.with_winit_window(|w| {
        if let Ok(RawWindowHandle::Win32(h)) = w.window_handle().map(|h| h.as_raw()) {
            let _ = unsafe { InvalidateRect(Some(HWND(h.hwnd.get() as _)), None, false) };
        }
    });
}

/// «Efectos de animación» apagado en Windows (Accesibilidad): Salo se queda quieto.
pub fn sin_animaciones() -> bool {
    use windows::core::BOOL;
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut si = BOOL(1);
    // Si no se puede leer, se anima: es lo normal.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut si).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    !si.as_bool()
}
