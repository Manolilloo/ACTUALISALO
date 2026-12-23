//! Orquesta una búsqueda: inventario, proveedores en paralelo, límites de tiempo y cancelación.

use crate::datos::Datos;
use crate::evaluacion::{evaluar, resumir, Parcial};
use crate::inventario::{huella, Cache, Inventario};
use crate::modelo::*;
use crate::politicas::{self, Ajustes, Politicas};
use crate::proveedores::{Cancelacion, Fallo, Proveedor};
use crate::util::ahora;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Una respuesta más reciente que esto vale si no ha cambiado nada en el equipo.
const REUTILIZAR: i64 = 5 * 60;
const LIMITE_INVENTARIO: Duration = Duration::from_secs(30);
/// Cada cuánto se mira si el usuario ha cancelado. Solo durante una búsqueda.
const PULSO: Duration = Duration::from_millis(50);
const CIERRE: Duration = Duration::from_millis(400);

pub struct Busqueda {
    pub proveedores: Vec<Arc<dyn Proveedor>>,
    /// Función que lee el equipo. Las pruebas ponen la suya.
    pub inventariar: Box<dyn FnOnce(&Cache) -> Inventario + Send>,
    /// Solo estos proveedores. El resultado no se guarda: estaría incompleto.
    pub solo: Option<Vec<String>>,
    /// No reutiliza respuestas recientes.
    pub forzar: bool,
    pub cancelar: Cancelacion,
}

impl Busqueda {
    pub fn normal(datos: &Datos, forzar: bool, cancelar: Cancelacion) -> Self {
        Self {
            proveedores: crate::proveedores::todos(&datos.ajustes(), datos.carpeta().to_path_buf()),
            inventariar: Box::new(crate::inventario::leer),
            solo: None,
            forzar,
            cancelar,
        }
    }

    /// Ejecuta la búsqueda y llama a `emitir` cada vez que hay algo nuevo que enseñar.
    /// Lo único que escribe es la base de datos propia.
    pub fn ejecutar(self, mut datos: Option<&mut Datos>, emitir: &mut dyn FnMut(&Resultado)) -> Resultado {
        let inicio = ahora();
        let (politicas, ajustes) = datos.as_deref().map(|d| (d.politicas(), d.ajustes())).unwrap_or_default();
        let mut parciales: Vec<Parcial> = self
            .proveedores
            .iter()
            .map(|p| {
                let f = p.ficha();
                Parcial {
                    informe: InformeProveedor {
                        id: f.id.into(),
                        nombre: f.nombre.into(),
                        estado: EstadoProveedor::Pendiente,
                        milisegundos: None,
                        abre_app: f.abre_app,
                        avisos: vec![],
                    },
                    respuesta: None,
                    le_corresponden: Default::default(),
                }
            })
            .collect();

        let cache = datos.as_deref().map(|d| d.cache_inventario()).unwrap_or_default();
        let (inv, leido) = inventariar(self.inventariar, cache, &self.cancelar);
        if let (true, Some(d)) = (leido, datos.as_deref_mut()) {
            let _ = d.guardar_inventario(&inv.cache);
        }
        let Inventario { elementos, avisos, .. } = inv;
        let inventario = Arc::new(elementos);
        let huella = huella(&inventario);
        for (p, parcial) in self.proveedores.iter().zip(&mut parciales) {
            parcial.le_corresponden = inventario.iter().filter(|i| p.le_corresponde(i)).map(|i| i.clave.clone()).collect();
        }

        let componer = |parciales: &[Parcial], estado: EstadoBusqueda| {
            componer(&inventario, parciales, &avisos, inicio, estado, &politicas, &ajustes)
        };

        // Arranque de los que no se pueden reutilizar.
        let (tx, rx) = channel();
        let mut plazos: Vec<Option<(Instant, Instant)>> = vec![None; parciales.len()];
        for (n, p) in self.proveedores.iter().enumerate() {
            if self.cancelar.cancelado() {
                break;
            }
            if self.solo.as_ref().is_some_and(|s| !s.iter().any(|x| x == p.ficha().id)) {
                parciales[n].informe.estado = EstadoProveedor::NoConsultado;
                continue;
            }
            let guardada = match (&datos, self.forzar) {
                (Some(d), false) if p.reutilizable() => d.respuesta_reciente(&clave_respuesta(&**p), huella, inicio - REUTILIZAR),
                _ => None,
            };
            if let Some((momento, r)) = guardada {
                parciales[n].informe.estado = EstadoProveedor::Correcto { momento, reutilizado: true };
                parciales[n].informe.avisos = r.avisos.clone();
                parciales[n].respuesta = Some(r);
                continue;
            }
            let (p, tx, inv, cancelar) = (p.clone(), tx.clone(), inventario.clone(), self.cancelar.clone());
            let t = Instant::now();
            plazos[n] = Some((t, t + p.ficha().limite));
            let hilo = std::thread::Builder::new().name(p.ficha().id.into()).spawn(move || {
                // Un error de programación en un proveedor no tumba a los demás.
                let r = catch_unwind(AssertUnwindSafe(|| p.consultar(&inv, &cancelar))).unwrap_or_else(|_| Err(Aviso::new("fallo_interno").into()));
                let _ = tx.send((n, r));
            });
            if hilo.is_err() {
                parciales[n].informe.estado = EstadoProveedor::Fallido { motivo: Aviso::new("fallo_interno") };
                plazos[n] = None;
            }
        }
        drop(tx);
        emitir(&componer(&parciales, EstadoBusqueda::EnCurso));

        while plazos.iter().any(Option::is_some) && !self.cancelar.cancelado() {
            let mut cambia = false;
            if let Ok((n, r)) = rx.recv_timeout(PULSO) {
                // Una respuesta fuera de plazo ya no cuenta, ni un error causado por cancelar.
                let anulada = r.is_err() && self.cancelar.cancelado();
                if let Some((t, _)) = plazos[n].take().filter(|_| !anulada) {
                    anotar(&mut parciales[n].informe, t, &r);
                    if let (Ok(r), Some(d)) = (&r, &datos) {
                        let _ = d.guardar_respuesta(&clave_respuesta(&*self.proveedores[n]), huella, ahora(), r);
                    }
                    parciales[n].respuesta = r.ok();
                    cambia = true;
                }
            }
            for (n, plazo) in plazos.iter_mut().enumerate() {
                if let Some((t, limite)) = *plazo {
                    if Instant::now() >= limite {
                        parciales[n].informe.estado = EstadoProveedor::TiempoAgotado;
                        parciales[n].informe.milisegundos = Some(t.elapsed().as_millis() as u64);
                        *plazo = None;
                        cambia = true;
                    }
                }
            }
            if cambia {
                emitir(&componer(&parciales, EstadoBusqueda::EnCurso));
            }
        }

        let cancelada = self.cancelar.cancelado();
        // Un momento para que cada proveedor cierre lo suyo: si el programa termina ya, no podría.
        let limite = Instant::now() + CIERRE;
        while cancelada && plazos.iter().any(Option::is_some) {
            match rx.recv_timeout(limite.saturating_duration_since(Instant::now())) {
                Ok((n, _)) => plazos[n] = None,
                Err(_) => break,
            }
        }
        for p in parciales.iter_mut().filter(|p| p.informe.estado == EstadoProveedor::Pendiente) {
            p.informe.estado = EstadoProveedor::Cancelado;
        }
        let mut r = componer(&parciales, if cancelada { EstadoBusqueda::Cancelada } else { EstadoBusqueda::Completa });
        r.fin = Some(ahora());
        // Una búsqueda cancelada no sustituye al último resultado completo.
        if let (false, Some(d)) = (cancelada || self.solo.is_some(), &datos) {
            if d.guardar_resultado(&r).is_err() {
                r.avisos.push(Aviso::new("no_se_pudo_guardar"));
            }
        }
        emitir(&r);
        r
    }
}

fn clave_respuesta(p: &dyn Proveedor) -> String {
    format!("{}/{}", p.ficha().id, p.variante())
}

/// Lee el equipo en otro hilo para poder cancelar o abandonar si se atasca.
fn inventariar(f: Box<dyn FnOnce(&Cache) -> Inventario + Send>, cache: Cache, cancelar: &Cancelacion) -> (Inventario, bool) {
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new().name("inventario".into()).spawn(move || {
        let _ = tx.send(catch_unwind(AssertUnwindSafe(|| f(&cache))).ok());
    });
    let limite = Instant::now() + LIMITE_INVENTARIO;
    while Instant::now() < limite && !cancelar.cancelado() {
        match rx.recv_timeout(PULSO) {
            Ok(Some(i)) => return (i, true),
            Ok(None) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => {}
        }
    }
    (Inventario { avisos: vec![Aviso::new("inventario_fallido")], ..Default::default() }, false)
}

fn anotar(i: &mut InformeProveedor, desde: Instant, r: &Result<Respuesta, Fallo>) {
    i.milisegundos = Some(desde.elapsed().as_millis() as u64);
    i.estado = match r {
        Ok(_) => EstadoProveedor::Correcto { momento: ahora(), reutilizado: false },
        Err(Fallo::NoAplica) => EstadoProveedor::NoAplica,
        Err(Fallo::Error(motivo)) => EstadoProveedor::Fallido { motivo: motivo.clone() },
    };
    if let Ok(r) = r {
        i.avisos = r.avisos.clone();
    }
}

fn componer(inventario: &[Instalado], parciales: &[Parcial], avisos: &[Aviso], inicio: i64, estado: EstadoBusqueda, politicas: &Politicas, ajustes: &Ajustes) -> Resultado {
    let (filas, apartadas, cobertura) = evaluar(inventario, parciales);
    let mut r = Resultado {
        formato: FORMATO,
        inicio,
        fin: None,
        estado,
        filas,
        apartadas,
        proveedores: parciales.iter().map(|p| p.informe.clone()).collect(),
        cobertura,
        inventario: resumir(inventario),
        avisos: avisos.to_vec(),
    };
    politicas::aplicar(&mut r, politicas, ajustes, ahora());
    r
}

/// Último resultado guardado, con las políticas de ahora.
pub fn ultimo(datos: &Datos) -> Option<Resultado> {
    let mut r = datos.ultimo()?;
    politicas::aplicar(&mut r, &datos.politicas(), &datos.ajustes(), ahora());
    Some(r)
}
