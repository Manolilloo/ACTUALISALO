//! Lleva un lote hasta el final: descargas en paralelo, instalaciones de una en una.

use super::diario::Paso;
use super::plan::fase;
use super::*;
use crate::datos::Datos;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Ritmo {
    pub descargas: usize,
    /// Repeticiones tras un error temporal.
    pub reintentos: u32,
    pub pausa: Duration,
    /// Cuánto se espera a otro instalador.
    pub espera_ocupado: Duration,
    /// Algunos instaladores tardan un poco en registrar la versión nueva.
    pub comprobaciones: u32,
}

impl Default for Ritmo {
    fn default() -> Self {
        Self { descargas: 3, reintentos: 2, pausa: Duration::from_secs(5), espera_ocupado: Duration::from_secs(600), comprobaciones: 3 }
    }
}

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct Avance {
    pub orden: Orden,
    pub paso: Paso,
    pub porcentaje: Option<u8>,
    pub fin: Option<Fin>,
    #[serde(skip)]
    avisos: Vec<Aviso>,
}

pub struct Lote {
    pub ordenes: Vec<Orden>,
    pub instaladores: HashMap<String, Arc<dyn Instalador>>,
    pub ritmo: Ritmo,
    pub cancelar: Cancelacion,
}

enum Suceso {
    Avance(usize, u8),
    Descargada(usize, Result<Vec<Aviso>, Fin>),
    Instalada(usize, Fin),
}

const PULSO: Duration = Duration::from_millis(50);

impl Lote {
    /// Devuelve cómo ha acabado cada orden. Sin diario no se instala nada.
    pub fn ejecutar(&self, datos: &mut Datos, emitir: &mut dyn FnMut(&[Avance])) -> Vec<Avance> {
        let mut v: Vec<Avance> = self.ordenes.iter().map(|o| Avance { orden: o.clone(), paso: Paso::Pendiente, porcentaje: None, fin: None, avisos: vec![] }).collect();
        let Ok(lote) = datos.abrir_lote(&self.ordenes) else {
            v.iter_mut().for_each(|a| cerrar(a, Fin::por(Desenlace::Omitida, Aviso::new("diario_no_escribe"))));
            emitir(&v);
            return v;
        };
        emitir(&v);
        let (tx, rx) = channel();
        std::thread::scope(|s| loop {
            let mut cambia = self.descartar(&mut v, datos, lote);

            while v.iter().filter(|a| a.paso == Paso::Descargando).count() < self.ritmo.descargas.max(1) {
                let Some(n) = v.iter().position(|a| a.paso == Paso::Pendiente) else { break };
                let _ = datos.anotar_paso(lote, n, Paso::Descargando);
                v[n].paso = Paso::Descargando;
                cambia = true;
                let tx = tx.clone();
                s.spawn(move || {
                    let r = self.descargar(n, &tx).map_err(|e| {
                        // «Ya no la ofrece» suele querer decir que se ha instalado por otro lado.
                        let o = &self.ordenes[n];
                        match e.clase == Clase::Definitivo && conseguida(o, &self.instalador(n).real(o)) == Some(true) {
                            true => Fin::new(Desenlace::YaEstaba),
                            false => fin_de(e),
                        }
                    });
                    let _ = tx.send(Suceso::Descargada(n, r));
                });
            }

            if !v.iter().any(|a| a.paso == Paso::Instalando) {
                if let Some(n) = siguiente(&v) {
                    // Si no queda escrito que empieza, tras un corte no se sabría: mejor no empezar.
                    match datos.anotar_paso(lote, n, Paso::Instalando) {
                        Err(_) => cerrar(&mut v[n], Fin::por(Desenlace::Omitida, Aviso::new("diario_no_escribe"))),
                        Ok(()) => {
                            (v[n].paso, v[n].porcentaje) = (Paso::Instalando, None);
                            let tx = tx.clone();
                            s.spawn(move || {
                                let fin = catch_unwind(AssertUnwindSafe(|| self.instalar(n, &tx)))
                                    .unwrap_or_else(|_| Fin::por(Desenlace::Incierta, Aviso::new("fallo_interno")));
                                let _ = tx.send(Suceso::Instalada(n, fin));
                            });
                        }
                    }
                    cambia = true;
                }
            }
            if cambia {
                emitir(&v);
            }
            if v.iter().all(|a| a.paso == Paso::Terminada) {
                break;
            }
            let Ok(suceso) = rx.recv_timeout(PULSO) else { continue };
            match suceso {
                Suceso::Avance(n, p) if v[n].porcentaje != Some(p) => v[n].porcentaje = Some(p.min(100)),
                Suceso::Avance(..) => continue,
                Suceso::Descargada(n, Ok(avisos)) => {
                    v[n].avisos = avisos;
                    let _ = datos.anotar_paso(lote, n, Paso::Descargada);
                    (v[n].paso, v[n].porcentaje) = (Paso::Descargada, None);
                }
                Suceso::Descargada(n, Err(fin)) => terminar(&mut v[n], datos, lote, n, fin),
                Suceso::Instalada(n, fin) => terminar(&mut v[n], datos, lote, n, fin),
            }
            emitir(&v);
        });
        let _ = datos.cerrar_lote(lote);
        v
    }

    /// Cierra lo que ya no tiene sentido hacer: cancelado, sin instalador o con una dependencia fallida.
    fn descartar(&self, v: &mut [Avance], datos: &Datos, lote: i64) -> bool {
        let mut cambia = false;
        loop {
            let caso = v.iter().enumerate().filter(|(_, a)| matches!(a.paso, Paso::Pendiente | Paso::Descargada)).find_map(|(n, a)| {
                if self.cancelar.cancelado() {
                    return Some((n, Fin::por(Desenlace::Cancelada, Aviso::new("instalacion_cancelada"))));
                }
                if !self.instaladores.contains_key(&a.orden.proveedor) {
                    return Some((n, Fin::por(Desenlace::Omitida, Aviso::new("no_instalable"))));
                }
                let falla = v.iter().find(|b| a.orden.depende_de.contains(&b.orden.id) && b.fin.as_ref().is_some_and(|f| !f.desenlace.bien()))?;
                Some((n, Fin::por(Desenlace::Omitida, Aviso::con("dependencia_fallida", falla.orden.nombre.clone()))))
            });
            let Some((n, fin)) = caso else { return cambia };
            terminar(&mut v[n], datos, lote, n, fin);
            cambia = true;
        }
    }

    fn instalador(&self, n: usize) -> &dyn Instalador {
        &*self.instaladores[&self.ordenes[n].proveedor]
    }

    /// `false` si se ha cancelado durante la pausa.
    fn pausar(&self) -> bool {
        let fin = Instant::now() + self.ritmo.pausa;
        while Instant::now() < fin {
            if self.cancelar.cancelado() {
                return false;
            }
            std::thread::sleep(PULSO.min(self.ritmo.pausa));
        }
        !self.cancelar.cancelado()
    }

    fn descargar(&self, n: usize, tx: &Sender<Suceso>) -> Result<Vec<Aviso>, Error> {
        let mut quedan = self.ritmo.reintentos;
        loop {
            let avance = |p| {
                let _ = tx.send(Suceso::Avance(n, p));
            };
            let r = catch_unwind(AssertUnwindSafe(|| self.instalador(n).descargar(&self.ordenes[n], &self.cancelar, &avance)))
                .unwrap_or_else(|_| Err(Error::new(Clase::Definitivo, Aviso::new("fallo_interno"))));
            match r {
                Err(e) if e.clase == Clase::Temporal && quedan > 0 => {
                    quedan -= 1;
                    if !self.pausar() {
                        return Err(Error::new(Clase::Cancelado, Aviso::new("instalacion_cancelada")));
                    }
                }
                r => return r,
            }
        }
    }

    fn instalar(&self, n: usize, tx: &Sender<Suceso>) -> Fin {
        let (o, i) = (&self.ordenes[n], self.instalador(n));
        let mut quedan = self.ritmo.reintentos;
        let mut limite = None;
        let avance = |p| {
            let _ = tx.send(Suceso::Avance(n, p));
        };
        let mut intentada = false;
        loop {
            // Antes de cada intento: puede haberse actualizado sola, o en el intento anterior.
            match conseguida(o, &i.real(o)) {
                Some(true) => return Fin::new(if intentada { Desenlace::Hecha } else { Desenlace::YaEstaba }),
                // Tras un intento fallido, sin saber cómo está, no se repite.
                None if intentada => return Fin::por(Desenlace::Incierta, Aviso::new("sin_confirmar")),
                _ => {}
            }
            let e = match i.instalar(o, &avance) {
                Ok(x) => return self.confirmar(o, i, x),
                Err(e) => e,
            };
            let cancelada = || Fin::por(Desenlace::Cancelada, Aviso::new("instalacion_cancelada"));
            match e.clase {
                // No ha llegado a empezar: no cuenta como intento.
                Clase::Ocupado => {
                    let hasta = *limite.get_or_insert_with(|| Instant::now() + self.ritmo.espera_ocupado);
                    if Instant::now() >= hasta {
                        return Fin::por(Desenlace::Omitida, e.aviso);
                    }
                    if !self.pausar() {
                        return cancelada();
                    }
                }
                Clase::Temporal if quedan > 0 => {
                    quedan -= 1;
                    intentada = true;
                    if !self.pausar() {
                        return cancelada();
                    }
                }
                Clase::Cancelado => return cancelada(),
                clase => {
                    // Un error no demuestra que no se haya instalado.
                    return match conseguida(o, &i.real(o)) {
                        Some(true) => Fin::por(Desenlace::Hecha, Aviso::new("error_pero_instalada")),
                        // Se perdió el contacto: aunque aún se vea la versión vieja, puede seguir trabajando.
                        _ if clase == Clase::Incierto => Fin::por(Desenlace::Incierta, e.aviso),
                        _ if clase == Clase::Atencion => Fin::por(Desenlace::RequiereAtencion, e.aviso),
                        _ => Fin::por(Desenlace::Fallida, e.aviso),
                    };
                }
            }
        }
    }

    /// El «todo bien» del instalador no basta.
    fn confirmar(&self, o: &Orden, i: &dyn Instalador, x: Instalacion) -> Fin {
        let con = |f: Fin| Fin { avisos: x.avisos.clone(), ..f };
        if let Some(a) = &x.atencion {
            return con(Fin::por(Desenlace::RequiereAtencion, a.clone()));
        }
        if x.reinicio {
            return con(Fin::new(Desenlace::PendienteDeReiniciar));
        }
        let mut r = None;
        for intento in 0..self.ritmo.comprobaciones.max(1) {
            if intento > 0 {
                std::thread::sleep(self.ritmo.pausa);
            }
            r = conseguida(o, &i.real(o));
            if r == Some(true) {
                return con(Fin::new(Desenlace::Hecha));
            }
        }
        match r {
            Some(_) => Fin::por(Desenlace::Fallida, Aviso::new("no_ha_cambiado")),
            None => Fin::por(Desenlace::Incierta, Aviso::new("sin_confirmar")),
        }
    }
}

fn fin_de(e: Error) -> Fin {
    // Ese aviso es el de la búsqueda.
    if e.aviso.codigo == "cancelado" {
        return Fin::por(Desenlace::Cancelada, Aviso::new("instalacion_cancelada"));
    }
    let d = match e.clase {
        Clase::Cancelado => Desenlace::Cancelada,
        Clase::Atencion => Desenlace::RequiereAtencion,
        _ => Desenlace::Fallida,
    };
    Fin::por(d, e.aviso)
}

fn cerrar(a: &mut Avance, mut fin: Fin) {
    // Lo que se contó al bajar solo importa si se ha instalado.
    if fin.desenlace.bien() && fin.desenlace != Desenlace::YaEstaba {
        fin.avisos.splice(0..0, std::mem::take(&mut a.avisos));
    }
    (a.paso, a.porcentaje, a.fin) = (Paso::Terminada, None, Some(fin));
}

fn terminar(a: &mut Avance, datos: &Datos, lote: i64, n: usize, fin: Fin) {
    cerrar(a, fin);
    let _ = datos.anotar_fin(lote, n, a.fin.as_ref().expect("recién puesto"));
}

/// La primera descargada, si no queda nada de una fase anterior ni dependencias por acabar.
fn siguiente(v: &[Avance]) -> Option<usize> {
    let actual = v.iter().filter(|a| a.paso != Paso::Terminada).map(|a| fase(&a.orden)).min()?;
    v.iter().position(|a| {
        a.paso == Paso::Descargada
            && fase(&a.orden) == actual
            && !v.iter().any(|b| b.paso != Paso::Terminada && a.orden.depende_de.contains(&b.orden.id))
    })
}
