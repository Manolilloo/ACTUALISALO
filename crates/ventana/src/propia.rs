//! ACTUALISALO se actualiza sola: la baja al abrir y la pone al cerrar, o al momento si se pide.

use super::*;
use nucleo::actualizar::propia::{self, Fuente, Lista};

const MIA: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub struct Propia {
    mirando: Option<Cancelacion>,
    lista: Option<Lista>,
}

pub fn conectar(v: &Ventana) {
    v.set_propia_estado(t("ui.propia_nota").into());
    v.on_propia_mirar(|| con_app(|a| a.mirar_propia(true)));
    v.on_propia_poner(|| con_app(App::poner_propia));
}

/// Un poco después de abrir, para no retrasar la ventana.
pub fn al_abrir() {
    let datos = carpeta();
    if let Some(n) = propia::novedades(&datos, MIA) {
        con_app(|a| a.anunciar(con("ui.propia_ya", &[&n.version]), n.notas, false));
    }
    slint::Timer::single_shot(std::time::Duration::from_secs(3), || {
        con_app(|a| {
            // Compilada para desarrollar, no: se cambiaría por la publicada.
            if a.se_actualiza_sola() && !cfg!(debug_assertions) {
                a.mirar_propia(false);
            }
        })
    });
}

/// Con la ventana ya cerrada. Si no se puede, se queda la de siempre y se intenta la próxima vez.
pub fn al_salir() {
    let p = con_app(|a| std::mem::take(&mut a.propia));
    if let Some(c) = p.mirando {
        c.cancelar();
    }
    let sola = con_app(|a| a.se_actualiza_sola());
    if let Some(l) = p.lista.filter(|_| sola) {
        let _ = propia::poner(l, &carpeta());
    }
}

impl App {
    fn se_actualiza_sola(&self) -> bool {
        self.datos.as_ref().is_some_and(|d| !d.ajustes().ventana.sin_actualizarse)
    }

    fn anunciar(&self, titulo: String, nota: String, se_puede_poner: bool) {
        if let Some(v) = self.ventana.upgrade() {
            v.set_propia_titulo(titulo.into());
            v.set_propia_nota(nota.into());
            v.set_propia_lista(se_puede_poner);
        }
    }

    fn estado_propia(&self, texto: String) {
        if let Some(v) = self.ventana.upgrade() {
            v.set_propia_estado(texto.into());
        }
    }

    fn mirar_propia(&mut self, a_mano: bool) {
        if self.propia.mirando.is_some() || self.propia.lista.is_some() {
            return;
        }
        let cancelar = Cancelacion::default();
        self.propia.mirando = Some(cancelar.clone());
        if a_mano {
            self.estado_propia(t("ui.propia_mirando").into());
        }
        let hacer = move || {
            if !a_mano && !propia::conviene() {
                return Ok(None);
            }
            propia::preparar(&Fuente::github(), MIA, &propia::carpeta()?, &cancelar)
        };
        lote::aparte(hacer, move |a, r| {
            a.propia.mirando = None;
            match r {
                Ok(Some(l)) => {
                    a.anunciar(con("ui.propia_lista", &[&l.version]), if a.se_actualiza_sola() { t("ui.propia_al_cerrar").into() } else { String::new() }, true);
                    a.estado_propia(con("ui.propia_lista", &[&l.version]));
                    a.propia.lista = Some(l);
                }
                Ok(None) if a_mano => a.estado_propia(t("ui.propia_al_dia").into()),
                // Si no lo ha pedido nadie, un fallo no molesta: solo se cuenta en Ajustes.
                Err(e) if a_mano || e.codigo != "propia_sin_publicar" => a.estado_propia(textos::aviso(&e)),
                _ => {}
            }
            soltar_memoria();
        });
    }

    fn poner_propia(&mut self) {
        if self.lote.as_ref().is_some_and(lote::EnCurso::en_marcha) {
            return self.anunciar(t("ui.propia_espera").into(), Default::default(), true);
        }
        let Some(l) = self.propia.lista.take() else { return };
        // Que no quede nada propio en marcha.
        if let Some(c) = &self.cancelar {
            c.cancelar();
        }
        match propia::poner(l, &carpeta()).and_then(|exe| std::process::Command::new(exe).spawn().map_err(|_| Aviso::new("propia_no_abre"))) {
            Ok(_) => {
                let _ = slint::quit_event_loop();
            }
            Err(e) => {
                self.anunciar(textos::aviso(&e), Default::default(), false);
                self.estado_propia(textos::aviso(&e));
            }
        }
    }
}
