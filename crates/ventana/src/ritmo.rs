//! El ritmo de la pantalla: cada imagen espera al refresco del monitor donde está la ventana, sea de
//! 60, 144 o 240 Hz. Slint ya pide imágenes algo más deprisa que el monitor; aquí se frenan hasta
//! su refresco. Quieta, la ventana no pinta y esto no hace nada.

use slint::winit_030::winit::{event::WindowEvent, platform::windows::MonitorHandleExtWindows};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use std::time::{Duration, Instant};
use windows::Wdk::Graphics::Direct3D::*;

/// Tras este rato quieta, la primera imagen sale sin esperar: así se responde antes al ratón.
const QUIETA: Duration = Duration::from_millis(50);

/// `al_cambiar_escala` se avisa al abrir y al pasar a un monitor con otra escala.
pub fn seguir(ventana: &slint::Window, mut al_cambiar_escala: impl FnMut() + 'static) {
    let (mut pantalla, mut antes, mut escala) = (None::<Pantalla>, None::<Instant>, 0.0);
    ventana.on_winit_window_event(move |w, e| {
        if matches!(e, WindowEvent::RedrawRequested) {
            if w.scale_factor() != escala {
                escala = w.scale_factor();
                al_cambiar_escala();
            }
            let mut a_tiempo = false;
            if antes.is_some_and(|a| a.elapsed() < QUIETA) {
                if let Some(m) = w.with_winit_window(|w| w.current_monitor()).flatten() {
                    let cual = m.hmonitor() as isize;
                    if pantalla.as_ref().is_none_or(|p| p.cual != cual) {
                        pantalla = Some(Pantalla::abrir(cual, &m.native_id()));
                    }
                    a_tiempo = pantalla.as_ref().unwrap().esperar();
                    if !a_tiempo && pantalla.as_ref().unwrap().salida.is_some() {
                        // Pantalla apagada o cambio de gráfica: a la próxima se vuelve a abrir.
                        pantalla = None;
                    }
                }
            }
            antes = Some(Instant::now());
            // El reloj de Slint cuenta en milisegundos enteros y se deja imágenes: mientras algo se mueve,
            // la siguiente se pide ya, y la espera de arriba la pone en su sitio. Sin esa espera, no: iría sin freno.
            if a_tiempo && w.has_active_animations() {
                w.with_winit_window(|w| w.request_redraw());
            }
        }
        EventResult::Propagate
    });
}

struct Pantalla {
    cual: isize,
    /// Adaptador y salida. Sin ellos no se espera y manda el reloj de Slint.
    salida: Option<(u32, u32)>,
}

impl Pantalla {
    fn abrir(cual: isize, nombre: &str) -> Self {
        let mut p = D3DKMT_OPENADAPTERFROMGDIDISPLAYNAME::default();
        for (a, b) in p.DeviceName.iter_mut().take(31).zip(nombre.encode_utf16()) {
            *a = b;
        }
        let bien = unsafe { D3DKMTOpenAdapterFromGdiDisplayName(&mut p) }.0 == 0;
        Self { cual, salida: bien.then_some((p.hAdapter, p.VidPnSourceId)) }
    }

    /// `false` si no se ha podido esperar.
    fn esperar(&self) -> bool {
        let Some((adaptador, salida)) = self.salida else { return false };
        let p = D3DKMT_WAITFORVERTICALBLANKEVENT { hAdapter: adaptador, hDevice: 0, VidPnSourceId: salida };
        unsafe { D3DKMTWaitForVerticalBlankEvent(&p) }.0 == 0
    }
}

impl Drop for Pantalla {
    fn drop(&mut self) {
        if let Some((adaptador, _)) = self.salida {
            let _ = unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: adaptador }) };
        }
    }
}
