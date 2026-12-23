//! Actualizar desde la ventana: revisar, seguir el avance y ver el resumen. La lógica está en el núcleo.

use super::*;
use nucleo::actualizar::diario::Paso;
use nucleo::actualizar::ejecutor::Avance;
use nucleo::actualizar::previo::Abierta;
use nucleo::actualizar::lote::{self, Pedido, Preparado};
use nucleo::actualizar::{Desenlace, Fin, Orden};
use std::collections::HashSet;

#[derive(Default)]
pub struct EnCurso {
    fase: Fase,
    /// Lo que se pidió al abrir la revisión.
    elegidas: Vec<String>,
    /// Lo que el usuario ha cambiado a mano al revisar.
    cambios: HashMap<String, bool>,
    cancelar: Cancelacion,
    confirmando: bool,
    cerrar_al_acabar: bool,
}

#[derive(Default)]
enum Fase {
    #[default]
    Preparando,
    Revisar(Box<Preparado>),
    EnMarcha(Vec<Avance>),
    Fin(Result<Vec<Avance>, Aviso>),
}

/// Ejecuta algo fuera del hilo de la ventana y trae el resultado a la aplicación.
pub(crate) fn aparte<R: Send + 'static>(hacer: impl FnOnce() -> R + Send + 'static, recibir: impl FnOnce(&mut App, R) + Send + 'static) {
    let _ = std::thread::Builder::new().name("lote".into()).spawn(move || {
        let r = hacer();
        let _ = slint::invoke_from_event_loop(move || con_app(|a| recibir(a, r)));
    });
}

impl EnCurso {
    pub fn en_marcha(&self) -> bool {
        matches!(self.fase, Fase::Preparando | Fase::EnMarcha(_))
    }
}

impl App {
    /// Al abrir, una lista de hace horas puede ofrecer lo que ya se actualizó por otro lado: se busca otra vez.
    /// No si hay una actualización a medias, que se retoma con la lista que tenía.
    pub fn buscar_si_es_vieja(&mut self) {
        let pendiente = self.datos.as_ref().is_none_or(lote::hay_pendiente);
        // Ajustes > Buscar al abrir: 0 si hace falta, 1 siempre, 2 nunca.
        let cuando = self.datos.as_ref().map(|d| d.ajustes().ventana.buscar_al_abrir).unwrap_or_default();
        let vieja = self.resultado.as_ref().is_some_and(|r| es_vieja(r.fin.unwrap_or(r.inicio), util::ahora()));
        if !pendiente && (cuando == 1 || cuando == 0 && vieja) {
            self.buscar(false);
        }
    }

    /// Al abrir: aclara lo que quedó a medias. No instala nada.
    pub fn ponerse_al_dia(&mut self) {
        if !self.datos.as_ref().is_some_and(lote::hay_pendiente) {
            return;
        }
        let hacer = || lote::ponerse_al_dia(&Datos::abrir(&carpeta()).map_err(|_| Aviso::new("diario_no_escribe"))?);
        aparte(hacer, |a, r| match r {
            Err(e) => a.mostrar_error(Err(e)),
            Ok(quedan) => {
                let Some(v) = a.ventana.upgrade() else { return };
                if quedan.is_empty() {
                    v.set_error(t("ui.retomado").into());
                } else {
                    a.marcas = a.resultado.iter().flat_map(|r| &r.filas).map(|f| (f.id.clone(), quedan.iter().any(|o| o.id == f.id))).collect();
                    v.set_error(con("ui.retomar", &[quedan.len().to_string()]).into());
                }
                a.pintar();
            }
        });
    }

    pub fn preparar(&mut self) {
        let Some(r) = &self.resultado else { return };
        let elegidas = r.filas.iter().filter(|f| f.marcada).map(|f| f.id.clone()).collect();
        self.mostrar_error(Ok(()));
        self.lote = Some(EnCurso { elegidas, ..Default::default() });
        self.revisar();
    }

    fn revisar(&mut self) {
        let (Some(l), Some(r)) = (&mut self.lote, &self.resultado) else { return };
        l.fase = Fase::Preparando;
        let (r, p) = (r.clone(), Pedido { elegidas: l.elegidas.clone(), ..Default::default() });
        aparte(
            move || {
                let inventario = nucleo::inventario::leer(&Default::default()).elementos;
                let mut listo = lote::preparar(&r, &inventario, &p);
                let dudas: Vec<String> = candidatas(&listo).into_iter().filter(|id| por_confirmar(&listo, id)).collect();
                if !dudas.is_empty() {
                    // Aún no son órdenes, pero también hay que decir si están abiertas.
                    listo.abiertas.extend(lote::preparar(&r, &inventario, &Pedido { saltos: dudas.clone(), elegidas: dudas, ..Default::default() }).abiertas);
                }
                listo
            },
            |a, p| {
                let Some(l) = a.lote.as_mut().filter(|l| matches!(l.fase, Fase::Preparando)) else { return };
                if nada_que_decidir(&p) {
                    let elegidas = l.elegidas.clone();
                    return a.empezar(Pedido { elegidas, ..Default::default() });
                }
                l.fase = Fase::Revisar(Box::new(p));
                a.pintar_lote();
            },
        );
        self.pintar_lote();
    }

    pub fn incluir(&mut self, id: &str, si: bool) {
        if let Some(l) = &mut self.lote {
            l.cambios.insert(id.into(), si);
        }
        self.pintar_lote();
    }

    pub fn pulsar(&mut self, boton: &str) {
        let Some(l) = &mut self.lote else {
            // Historial.
            return self.ver(0);
        };
        match (&l.fase, boton) {
            (Fase::Revisar(p), "aceptar") => {
                let pedido = pedido(p, &l.cambios, true);
                return self.empezar(pedido);
            }
            (Fase::Revisar(p), "extra") => {
                let pedido = pedido(p, &l.cambios, false);
                return self.empezar(pedido);
            }
            (Fase::EnMarcha(_), "cerrar") => l.cancelar.cancelar(),
            (Fase::Fin(_), "extra") if !l.confirmando => l.confirmando = true,
            (Fase::Fin(Ok(v)), "extra") => {
                let drivers = sin_punto(v);
                if drivers.is_empty() {
                    return self.mostrar_en_lote(lote::reiniciar());
                }
                return self.empezar(Pedido { elegidas: drivers, sin_punto: true, ..Default::default() });
            }
            (Fase::Fin(r), _) => {
                let algo = r.as_ref().is_ok_and(|v| v.iter().any(|a| a.fin.as_ref().is_some_and(|f| f.desenlace.bien())));
                self.lote = None;
                self.ver(0);
                // La lista de antes ya no vale.
                if algo {
                    self.buscar(true);
                }
                return;
            }
            (_, "cerrar") => {
                self.lote = None;
                return self.ver(0);
            }
            _ => {}
        }
        self.pintar_lote();
    }

    fn empezar(&mut self, pedido: Pedido) {
        let (Some(l), Some(r)) = (&mut self.lote, &self.resultado) else { return };
        let cancelar = Cancelacion::default();
        (l.fase, l.cancelar, l.confirmando) = (Fase::EnMarcha(vec![]), cancelar.clone(), false);
        let r = r.clone();
        let hacer = move || {
            let mut datos = Datos::abrir(&carpeta()).map_err(|_| Aviso::new("diario_no_escribe"))?;
            let plan = lote::preparar(&r, &nucleo::inventario::leer(&Default::default()).elementos, &pedido);
            plan.ejecutar(&mut datos, cancelar, &mut |v| {
                let v = v.to_vec();
                let _ = slint::invoke_from_event_loop(move || {
                    con_app(|a| {
                        if let Some(EnCurso { fase: Fase::EnMarcha(antes), .. }) = &mut a.lote {
                            *antes = v;
                            a.pintar_lote();
                        }
                    })
                });
            })
        };
        aparte(hacer, |a, r| {
            let Some(l) = &mut a.lote else { return };
            l.fase = Fase::Fin(r);
            if l.cerrar_al_acabar {
                let _ = slint::quit_event_loop();
            }
            a.pintar_lote();
        });
        self.pintar_lote();
    }

    /// A media instalación no se corta: se cancela lo demás y se cierra al terminar. Si se insiste, se cierra.
    pub fn al_cerrar(&mut self) -> slint::CloseRequestResponse {
        match &mut self.lote {
            Some(l) if matches!(l.fase, Fase::EnMarcha(_)) && !l.cerrar_al_acabar => {
                l.cancelar.cancelar();
                l.cerrar_al_acabar = true;
                self.pintar_lote();
                slint::CloseRequestResponse::KeepWindowShown
            }
            _ => slint::CloseRequestResponse::HideWindow,
        }
    }

    pub fn ver_historial(&mut self) {
        let (Some(v), Some(d)) = (self.ventana.upgrade(), &self.datos) else { return };
        let historial = d.historial(50).unwrap_or_default();
        self.pedir_iconos(historial.iter().flat_map(|l| &l.pasos).map(|p| (clave_icono(&p.orden), p.orden.nombre.clone())));
        let mut filas = vec![];
        for l in historial {
            let fecha = util::fecha_y_hora(l.inicio);
            filas.push(PasoUi { nombre: fecha.as_str().into(), accesible: fecha.into(), cabecera: true, ..Default::default() });
            let mut pasos: Vec<_> = l.pasos.iter().map(|p| self.paso_ui(&p.orden, textos::marcha(p.paso, None, p.fin.as_ref()), nivel_de(Paso::Pendiente, p.fin.as_ref()))).collect();
            extremos(&mut pasos);
            filas.extend(pasos);
        }
        v.set_lote_titulo(t("ui.historial_titulo").into());
        v.set_lote_nota(Default::default());
        poner(v.get_lote_filas(), filas, |m| v.set_lote_filas(m));
        v.set_lote_aceptar(Default::default());
        v.set_lote_extra(Default::default());
        v.set_lote_cerrar(Default::default());
        v.set_vista(3);
    }

    fn ver(&self, vista: i32) {
        if let Some(v) = self.ventana.upgrade() {
            v.set_vista(vista);
        }
    }

    fn mostrar_en_lote(&self, r: Result<(), Aviso>) {
        if let (Some(v), Err(a)) = (self.ventana.upgrade(), r) {
            v.set_lote_nota(textos::aviso(&a).into());
        }
    }

    pub fn pintar_lote(&self) {
        let (Some(v), Some(l)) = (self.ventana.upgrade(), &self.lote) else { return };
        let titulo;
        let (mut nota, mut filas, mut aceptar, mut extra) = (vec![], vec![], String::new(), "");
        let mut cerrar = t("ui.volver");
        let mut isla = IslaUi::default();
        match &l.fase {
            Fase::Preparando => titulo = t("ui.lote_preparando").into(),
            Fase::Revisar(p) => {
                titulo = t("ui.lote_revisar").into();
                nota.extend(p.avisos.iter().map(textos::aviso));
                if !p.abiertas.is_empty() {
                    nota.push(t("ui.lote_revisar_abiertas").into());
                    if !pedido(p, &l.cambios, false).elegidas.is_empty() {
                        extra = t("ui.lote_sin_cerrar");
                    }
                }
                if p.pide_permiso {
                    nota.push(t("ui.lote_permiso").into());
                }
                filas = self.filas_de_revision(p, l);
                let n = filas.iter().filter(|f| f.marcada).count();
                if n > 0 {
                    let cierra = !pedido(p, &l.cambios, true).cerrar.is_empty();
                    aceptar = con(if cierra { "ui.lote_cerrar_y_empezar" } else { "ui.lote_empezar" }, &[n.to_string()]);
                }
            }
            Fase::EnMarcha(a) => {
                let hechas = a.iter().filter(|a| a.fin.is_some()).count();
                titulo = if a.is_empty() { t("ui.lote_esperando_permiso").into() } else { con("ui.lote_en_marcha", &[hechas.to_string(), a.len().to_string()]) };
                cerrar = t("ui.lote_cancelar");
                if l.cancelar.cancelado() {
                    nota.push(t(if l.cerrar_al_acabar { "ui.lote_cerrando" } else { "ui.lote_cancelando" }).into());
                    cerrar = "";
                } else if a.iter().any(|a| a.paso == Paso::Instalando) {
                    nota.push(t("ui.lote_si_espera").into());
                }
                filas = a.iter().map(|a| self.avance_ui(a)).collect();
                isla = self.isla_de(a);
            }
            Fase::Fin(Err(a)) => {
                titulo = t("ui.lote_error").into();
                nota.push(textos::aviso(a));
            }
            Fase::Fin(Ok(a)) => {
                let cuantas = |f: &dyn Fn(Desenlace) -> bool| a.iter().filter(|a| a.fin.as_ref().is_some_and(|x| f(x.desenlace))).count();
                let reinicio = cuantas(&|d| d == Desenlace::PendienteDeReiniciar);
                let bien = cuantas(&Desenlace::bien) - reinicio;
                titulo = con("ui.lote_resumen", &[bien, a.len() - bien - reinicio, reinicio].map(|n| n.to_string()));
                filas = a.iter().map(|a| self.avance_ui(a)).collect();
                let drivers = !sin_punto(a).is_empty();
                if drivers || reinicio > 0 {
                    extra = t(if drivers { "ui.lote_sin_punto" } else if l.confirmando { "ui.lote_reiniciar_si" } else { "ui.lote_reiniciar" });
                    if l.confirmando || drivers {
                        nota.push(t(if drivers { "ui.lote_sin_punto_nota" } else { "ui.lote_reiniciar_nota" }).into());
                    }
                }
            }
        }
        extremos(&mut filas);
        // Al irse, la isla sube con lo último que decía.
        if !isla.visible {
            isla = IslaUi { visible: false, ..v.get_isla() };
        }
        v.set_isla(isla);
        v.set_lote_titulo(titulo.into());
        v.set_lote_nota(nota.join("\n").into());
        poner(v.get_lote_filas(), filas, |m| v.set_lote_filas(m));
        v.set_lote_aceptar(aceptar.into());
        v.set_lote_extra(extra.into());
        v.set_lote_cerrar(cerrar.into());
        v.set_vista(2);
    }

    fn filas_de_revision(&self, p: &Preparado, l: &EnCurso) -> Vec<PasoUi> {
        let elegibles: HashSet<String> = candidatas(p).into_iter().collect();
        let casilla = |mut f: PasoUi, id: &str| {
            if elegibles.contains(id) {
                f.marcar = con("ui.lote_incluir", &[f.nombre.as_str()]).into();
                f.marcada = *l.cambios.get(id).unwrap_or(&true);
            }
            f
        };
        let mut v: Vec<PasoUi> = p
            .ordenes
            .iter()
            .map(|o| {
                let abierta = p.abiertas.iter().find(|a| a.id == o.id);
                let nota = abierta.map(nota_abierta);
                casilla(self.paso_ui(o, nota.unwrap_or_default(), if abierta.is_some() { 3 } else { 0 }), &o.id)
            })
            .collect();
        v.extend(p.rechazadas.iter().map(|(id, a)| {
            let fila = self.fila(id);
            let nombre = fila.map_or(id.as_str(), |f| f.nombre.as_str());
            let estado = match a.codigo.as_str() {
                "salto_sin_confirmar" => t("ui.lote_salto").to_string(),
                "dudosa_sin_confirmar" => t("ui.lote_dudosa").to_string(),
                _ => textos::aviso(a),
            };
            let estado = p.abiertas.iter().find(|a| a.id == *id).map(|a| format!("{estado}. {}", nota_abierta(a))).unwrap_or(estado);
            let versiones = fila.map(|f| a_la_vista(f.instalada.as_deref(), f.disponible.as_deref())).unwrap_or_default();
            let imagen = fila.map(|f| self.iconos.chico(self.clave_icono(f))).unwrap_or_default();
            casilla(PasoUi { imagen, ..montar(id, nombre, fila.map_or(Tipo::Programa, |f| f.tipo), versiones, estado, 3) }, id)
        }));
        // Lo que hay que decidir, arriba.
        v.sort_by_key(|f| f.nivel != 3);
        v
    }

    fn avance_ui(&self, a: &Avance) -> PasoUi {
        self.paso_ui(&a.orden, textos::marcha(a.paso, a.porcentaje, a.fin.as_ref()), nivel_de(a.paso, a.fin.as_ref()))
    }

    fn paso_ui(&self, o: &Orden, estado: String, nivel: i32) -> PasoUi {
        let imagen = self.iconos.chico(clave_icono(o));
        PasoUi { imagen, ..montar(&o.id, &o.nombre, o.tipo, a_la_vista(o.desde.as_deref(), o.hasta.as_deref()), estado, nivel) }
    }

    /// Qué se está instalando ahora. Entre una y otra, la última que se ha tocado.
    fn isla_de(&self, v: &[Avance]) -> IslaUi {
        let hechas = v.iter().filter(|a| a.fin.is_some()).count();
        let fallidas = v.iter().filter(|a| a.fin.as_ref().is_some_and(|f| !f.desenlace.bien())).count();
        let Some(a) = v.iter().find(|a| a.fin.is_none() && a.paso == Paso::Instalando).or_else(|| v.iter().find(|a| a.fin.is_none())) else { return Default::default() };
        let mut texto = if a.paso == Paso::Instalando { con("ui.isla", &[(hechas + 1).to_string(), v.len().to_string()]) } else { textos::marcha(a.paso, a.porcentaje, None) };
        if fallidas > 0 {
            texto = con("ui.isla_problemas", &[texto, fallidas.to_string()]);
        }
        IslaUi {
            visible: true,
            nombre: a.orden.nombre.as_str().into(),
            texto: texto.into(),
            inicial: inicial(&a.orden.nombre),
            icono: simbolo(a.orden.tipo),
            tono: tono(&a.orden.nombre, a.orden.tipo),
            imagen: self.iconos.chico(clave_icono(&a.orden)),
            hechas: hechas as i32,
            fallidas: fallidas as i32,
            total: v.len() as i32,
        }
    }
}

fn clave_icono(o: &Orden) -> Option<String> {
    nucleo::iconos::clave(o.clave_instalado.as_deref(), None)
}

/// Sin apps abiertas, avisos ni nada que confirmar, sobra la revisión: se empieza ya.
pub fn nada_que_decidir(p: &Preparado) -> bool {
    !p.ordenes.is_empty() && p.abiertas.is_empty() && p.rechazadas.is_empty() && p.avisos.is_empty()
}

/// Lo que se puede incluir. Todo sale marcado: los saltos y las dudosas los marcó antes el usuario en la
/// lista, y aquí se le explican antes de aceptar.
fn candidatas(p: &Preparado) -> Vec<String> {
    p.ordenes.iter().map(|o| &o.id).chain(p.rechazadas.iter().map(|(id, _)| id).filter(|id| por_confirmar(p, id))).cloned().collect()
}

fn nota_abierta(a: &Abierta) -> String {
    con(if a.se_cierra { "ui.lote_abierta_se_cierra" } else { "ui.lote_abierta" }, &[a.procesos.join(", ")])
}

fn por_confirmar(p: &Preparado, id: &str) -> bool {
    p.rechazadas.iter().any(|(x, a)| x == id && matches!(a.codigo.as_str(), "salto_sin_confirmar" | "dudosa_sin_confirmar"))
}

/// Lo aceptado al revisar. Sin `cerrar`, las apps abiertas se dejan para otro día.
pub fn pedido(p: &Preparado, cambios: &HashMap<String, bool>, cerrar: bool) -> Pedido {
    let abierta = |id: &String| p.abiertas.iter().any(|a| a.id == *id);
    let elegidas: Vec<String> = candidatas(p).into_iter().filter(|id| *cambios.get(id).unwrap_or(&true) && (cerrar || !abierta(id))).collect();
    let saltos: Vec<String> = elegidas.iter().filter(|id| por_confirmar(p, id)).cloned().collect();
    Pedido { cerrar: elegidas.iter().filter(|id| abierta(id)).cloned().collect(), saltos, elegidas, ..Default::default() }
}

/// Drivers que no se han instalado por no haber punto de restauración.
fn sin_punto(v: &[Avance]) -> Vec<String> {
    let parado = |a: &&Avance| a.fin.as_ref().and_then(|f| f.motivo.as_ref()).is_some_and(|m| m.codigo == "sin_punto");
    v.iter().filter(parado).map(|a| a.orden.id.clone()).collect()
}

/// 0 en espera, 1 bien, 2 en marcha, 3 con problemas.
fn nivel_de(paso: Paso, fin: Option<&Fin>) -> i32 {
    match fin {
        Some(f) if f.desenlace.bien() => 1,
        Some(_) => 3,
        None => if paso == Paso::Instalando { 2 } else { 0 },
    }
}

/// La tarjeta redondea su primera y su última fila.
fn extremos(filas: &mut [PasoUi]) {
    let n = filas.len();
    for (i, f) in filas.iter_mut().enumerate() {
        (f.primera, f.ultima) = (i == 0, i + 1 == n);
    }
}

fn montar(id: &str, nombre: &str, tipo: Tipo, versiones: String, estado: String, nivel: i32) -> PasoUi {
    let accesible = [nombre, &versiones, &estado].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(", ");
    PasoUi { id: id.into(), nombre: nombre.into(), versiones: versiones.into(), estado: estado.into(), accesible: accesible.into(), nivel, inicial: inicial(nombre), icono: simbolo(tipo), tono: tono(nombre, tipo), ..Default::default() }
}

/// Más de dos horas.
pub fn es_vieja(hecha: i64, ahora: i64) -> bool {
    ahora - hecha > 2 * 3600
}
