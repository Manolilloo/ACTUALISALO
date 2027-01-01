//! Ventana de ACTUALISALO. Solo pinta y avisa al núcleo: aquí no hay lógica de actualización.
#![windows_subsystem = "windows"]

mod cierre;
mod iconos;
mod lote;
mod pintura;
#[cfg(test)]
mod pruebas;
mod ritmo;
mod barra;
mod propia;
mod unir;

use nucleo::datos::{carpeta, Datos};
use nucleo::modelo::*;
use nucleo::motor::{ultimo, Busqueda};
use nucleo::politicas::{self, Seleccion, TipoNvidia};
use nucleo::proveedores::Cancelacion;
use nucleo::textos::{self, con, de_codigo, t};
use nucleo::{abrir, util};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::HashMap;

slint::include_modules!();

#[derive(Default)]
struct App {
    ventana: Weak<Ventana>,
    datos: Option<Datos>,
    resultado: Option<Resultado>,
    /// Lo que el usuario marca a mano se respeta aunque lleguen más resultados.
    marcas: HashMap<String, bool>,
    elegida: Option<String>,
    seccion: Option<Grupo>,
    /// Lo escrito en «Filtrar por nombre», en minúsculas.
    filtro: String,
    /// Búsqueda en marcha. El número descarta avisos de una anterior.
    cancelar: Option<Cancelacion>,
    turno: u64,
    lote: Option<lote::EnCurso>,
    iconos: iconos::Iconos,
    /// Programa sin fuente que se va a unir con WinGet: clave y nombre.
    elegido: Option<(String, String)>,
    propia: propia::Propia,
}

thread_local!(static APP: RefCell<App> = RefCell::default());

fn con_app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with(|a| f(&mut a.borrow_mut()))
}

fn main() -> Result<(), slint::PlatformError> {
    if std::env::args().nth(1).as_deref() == Some(nucleo::iconos::ORDEN) {
        nucleo::iconos::atender();
        return Ok(());
    }
    let v = Ventana::new()?;
    v.set_sistema_quieto(barra::sin_animaciones());
    conectar(&v, Datos::abrir(&carpeta()).ok());
    con_app(App::ponerse_al_dia);
    con_app(App::buscar_si_es_vieja);
    propia::al_abrir();
    let ventana = v.as_weak();
    ritmo::seguir(v.window(), move || {
        // Se avisa a mitad de un dibujo: se vuelve a pintar justo después.
        let ventana = ventana.clone();
        slint::Timer::single_shot(Default::default(), move || {
            if let Some(v) = ventana.upgrade() {
                barra::redondear(v.window());
                barra::poner_icono(v.window());
                con_app(|a| a.cambiar_escala(v.window().scale_factor()));
            }
        });
    });

    slint::Timer::single_shot(Default::default(), cierre::proteger);
    // A veces Windows borra la primera imagen al enseñar la ventana y no avisa: se queda vacía hasta
    // que algo la tape o la mueva. Pedírselo a Windows, y no solo a Slint, lo arregla.
    for ms in [250, 1000] {
        let ventana = v.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || {
            if let Some(v) = ventana.upgrade() {
                barra::repintar(v.window());
            }
        });
    }
    v.run()?;

    // Al cerrar a media búsqueda se cancela y se deja un momento para cerrar lo que se haya abierto.
    if let Some(c) = con_app(|a| a.cancelar.take()) {
        c.cancelar();
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    propia::al_salir();
    Ok(())
}

/// Pone en la ventana los gustos guardados.
fn poner_preferencias(v: &Ventana, p: &politicas::Preferencias) {
    v.set_tema(p.tema.into());
    v.set_acento(p.acento.into());
    v.set_salo(p.sin_salo.into());
    v.set_densidad(p.compacta.into());
    v.set_animaciones(p.animaciones.into());
    v.set_fondo(p.fondo_liso.into());
    v.set_iconos(p.sin_iconos.into());
    v.set_al_abrir(p.buscar_al_abrir.into());
    v.set_propia_no(p.sin_actualizarse.into());
}

/// Une la ventana con los datos y con cada acción. No busca ni instala nada.
fn conectar(v: &Ventana, datos: Option<Datos>) {
    v.global::<T>().on_t(|clave| t(&clave).into());
    v.global::<Pintura>().on_fondo(|ancho, alto, escala, base, azul, rosa, verde| {
        pintura::fondo(ancho, alto, base, [(0.12, 0.08, 620.0 * escala, azul), (0.96, 0.18, 640.0 * escala, rosa), (0.62, 1.08, 680.0 * escala, verde)])
    });
    v.global::<Pintura>().set_mancha(pintura::mancha());
    v.set_version(con("ui.version", &[env!("CARGO_PKG_VERSION")]).into());

    match &datos {
        Some(d) => {
            let a = d.ajustes();
            v.set_nvidia((a.nvidia == TipoNvidia::Studio).into());
            v.set_espera(a.espera_dias as i32);
            v.set_portables(a.portables.into());
            poner_preferencias(v, &a.ventana);
        }
        None => v.set_error(t("ui.sin_datos").into()),
    }
    let resultado = datos.as_ref().and_then(ultimo);
    con_app(|a| {
        (a.ventana, a.datos, a.resultado) = (v.as_weak(), datos, resultado);
        a.pintar();
    });

    v.on_buscar(|forzar| con_app(|a| a.buscar(forzar)));
    v.on_cancelar(|| {
        con_app(|a| {
            if let Some(c) = &a.cancelar {
                c.cancelar();
            }
        })
    });
    v.on_elegir(|id| {
        con_app(|a| {
            let repetida = a.elegida.as_deref() == Some(id.as_str());
            a.elegida = (!id.is_empty() && !repetida).then(|| id.to_string());
            a.pintar();
        })
    });
    v.on_ir(|id| con_app(|a| a.ir(&id)));
    v.on_filtrar(|texto| {
        con_app(|a| {
            a.filtro = texto.trim().to_lowercase();
            a.pintar();
        })
    });
    v.on_marcar(|id, si| {
        con_app(|a| {
            a.marcas.insert(id.to_string(), si);
            a.pintar();
        })
    });
    v.on_marcar_grupo(|cual| con_app(|a| a.marcar_grupo(&cual)));
    v.on_abrir(|id| con_app(|a| a.abrir(&id)));
    unir::conectar(v);
    barra::conectar(v);
    propia::conectar(v);
    v.on_abrir_proveedor(|id| {
        con_app(|a| {
            let destino = a.resultado.as_ref().and_then(|r| r.proveedores.iter().find(|p| p.id == id.as_str())).and_then(|p| p.abre_app);
            if let Some(d) = destino {
                a.mostrar_error(abrir::abrir(d));
            }
        })
    });
    v.on_accion(|que| con_app(|a| a.accion(&que)));
    v.on_ajustes_cambiados(|| con_app(App::guardar_ajustes));
    v.on_abrir_carpeta_datos(|| con_app(|a| a.mostrar_error(abrir::abrir_carpeta(&carpeta()))));
    let w = v.as_weak();
    v.on_restablecer(move || {
        if let Some(v) = w.upgrade() {
            // Cuándo buscar y si se actualiza sola no son apariencia: se quedan como estaban.
            poner_preferencias(&v, &politicas::Preferencias { buscar_al_abrir: v.get_al_abrir().clamp(0, 2) as u8, sin_actualizarse: v.get_propia_no() == 1, ..Default::default() });
        }
        con_app(App::guardar_ajustes);
    });
    v.on_actualizar(|| con_app(App::preparar));
    v.on_historial(|| con_app(App::ver_historial));
    // Un doble clic no abre dos pestañas.
    let ultima = std::cell::Cell::new(None::<std::time::Instant>);
    v.on_apoyar(move || {
        if ultima.replace(Some(std::time::Instant::now())).is_none_or(|u| u.elapsed().as_secs() >= 2) {
            con_app(|a| a.mostrar_error(abrir::abrir_enlace(abrir::APOYAR)));
        }
    });
    let w = v.as_weak();
    v.on_avisar(move |idea, texto, nombre| {
        let Some(v) = w.upgrade().filter(|v| v.get_aviso_estado() != 1) else { return };
        v.set_aviso_estado(1);
        let w = w.clone();
        let hilo = std::thread::Builder::new().name("buzon".into()).spawn(move || {
            let r = nucleo::red::avisar(idea, &texto, &nombre);
            let _ = w.upgrade_in_event_loop(move |v| match r {
                Ok(()) => {
                    v.set_aviso_texto("".into());
                    v.set_aviso_estado(2);
                }
                Err(por_que) => {
                    v.set_aviso_nota(if por_que.is_empty() { nucleo::textos::t("ui.avisar_sin_red").into() } else { por_que.into() });
                    v.set_aviso_estado(3);
                }
            });
        });
        if hilo.is_err() {
            v.set_aviso_estado(0);
        }
    });
    v.on_lote_marcar(|id, si| con_app(|a| a.incluir(&id, si)));
    v.on_lote_pulsar(|boton| con_app(|a| a.pulsar(&boton)));
    v.window().on_close_requested(|| con_app(App::al_cerrar));
}

impl App {
    fn buscar(&mut self, forzar: bool) {
        if self.cancelar.is_some() {
            return;
        }
        let cancelar = Cancelacion::default();
        self.cancelar = Some(cancelar.clone());
        self.turno += 1;
        let turno = self.turno;
        self.marcas.clear();
        self.iconos.olvidar_los_que_faltan();
        self.elegida = None;
        // Sin base de datos no se puede actualizar: ese aviso no se quita.
        if self.datos.is_some() {
            self.mostrar_error(Ok(()));
        }
        self.pintar();
        let ajustes = self.datos.as_ref().map(|d| d.ajustes()).unwrap_or_default();
        let hilo = std::thread::Builder::new().name("busqueda".into()).spawn(move || {
            let mut datos = Datos::abrir(&carpeta()).ok();
            let busqueda = match &datos {
                Some(d) => Busqueda::normal(d, forzar, cancelar),
                None => Busqueda {
                    proveedores: nucleo::proveedores::todos(&ajustes, carpeta()),
                    inventariar: Box::new(nucleo::inventario::leer),
                    solo: None,
                    forzar,
                    cancelar,
                },
            };
            busqueda.ejecutar(datos.as_mut(), &mut |r| {
                let r = r.clone();
                let _ = slint::invoke_from_event_loop(move || con_app(|a| a.recibir(turno, r)));
            });
        });
        if hilo.is_err() {
            self.cancelar = None;
            self.mostrar_error(Err(Aviso::new("fallo_interno")));
            self.pintar();
        }
    }

    fn recibir(&mut self, turno: u64, r: Resultado) {
        if turno != self.turno {
            return;
        }
        if r.estado != EstadoBusqueda::EnCurso {
            self.cancelar = None;
        }
        self.resultado = Some(r);
        self.reaplicar();
        if self.cancelar.is_none() {
            // Las versiones de lo unido a mano cambian con cada búsqueda.
            self.pintar_enlaces();
            self.animar();
            soltar_memoria();
        }
    }

    fn animar(&self) {
        if let Some(v) = self.ventana.upgrade() {
            v.invoke_anima();
        }
    }

    fn ir(&mut self, id: &str) {
        let nueva = Grupo::TODOS.into_iter().find(|g| g.id() == id);
        if nueva != self.seccion {
            self.seccion = nueva;
            self.elegida = None;
            self.animar();
        }
        if let Some(v) = self.ventana.upgrade() {
            v.set_vista(0);
        }
        self.pintar();
    }

    /// Las políticas pueden haber cambiado durante la búsqueda.
    fn reaplicar(&mut self) {
        if let (Some(r), Some(d)) = (&mut self.resultado, &self.datos) {
            politicas::aplicar(r, &d.politicas(), &d.ajustes(), util::ahora());
        }
        self.pintar();
    }

    fn fila(&self, id: &str) -> Option<&Fila> {
        let r = self.resultado.as_ref()?;
        r.filas.iter().chain(&r.apartadas).find(|f| f.id == id)
    }

    fn fila_elegida(&self) -> Option<&Fila> {
        self.fila(self.elegida.as_deref()?)
    }

    fn marcar_grupo(&mut self, cual: &str) {
        let s = match cual {
            "todo" => Seleccion::Todo,
            "recomendadas" => Seleccion::Recomendadas,
            _ => Seleccion::Nada,
        };
        // Solo toca lo que se está viendo: con un filtro puesto, lo demás se queda como estaba.
        if let Some(r) = &self.resultado {
            let mut filas = r.filas.clone();
            politicas::seleccionar(&mut filas, s);
            let nuevas: Vec<_> = filas.iter().filter(|f| self.se_ve(f, grupo(f))).map(|f| (f.id.clone(), f.marcada)).collect();
            self.marcas.extend(nuevas);
        }
        self.pintar();
    }

    fn abrir(&mut self, id: &str) {
        if let Some(Accion::AbrirApp(d)) = self.fila(id).map(|f| f.accion) {
            self.mostrar_error(abrir::abrir(d));
        }
    }

    /// Los botones del detalle.
    fn accion(&mut self, que: &str) {
        if que != "novedades" {
            return self.politica(que);
        }
        if let Some(url) = self.fila_elegida().and_then(|f| f.detalle.novedades_url.clone()) {
            self.mostrar_error(abrir::abrir_enlace(&url));
        }
    }

    fn politica(&mut self, que: &str) {
        let Some(f) = self.fila_elegida() else { return };
        let (id, instalada) = (f.id.clone(), f.instalada.clone());
        let Some(d) = &self.datos else { return };
        let mut p = d.politicas().remove(&id).unwrap_or_default();
        match que {
            "excluir" => p.excluida = true,
            "posponer" => p.pospuesta_hasta = Some(util::ahora() + 7 * 86_400),
            // Sin versión instalada conocida no hay nada que fijar: equivale a excluir.
            "fijar" => match instalada {
                Some(v) => p.fijada = Some(v),
                None => p.excluida = true,
            },
            "beta" => p.acepta_beta = true,
            _ => p = Default::default(),
        }
        if d.guardar_politica(&id, &p).is_err() {
            self.mostrar_error(Err(Aviso::new("no_se_pudo_guardar")));
        }
        self.reaplicar();
    }

    fn guardar_ajustes(&mut self) {
        let Some(v) = self.ventana.upgrade() else { return };
        let Some(d) = &self.datos else { return };
        let a = politicas::Ajustes {
            nvidia: if v.get_nvidia() == 1 { TipoNvidia::Studio } else { TipoNvidia::GameReady },
            espera_dias: v.get_espera().clamp(0, 365) as u32,
            portables: v.get_portables().trim().into(),
            enlaces: d.ajustes().enlaces,
            ventana: politicas::Preferencias {
                tema: v.get_tema().clamp(0, 2) as u8,
                acento: v.get_acento().clamp(0, 3) as u8,
                sin_salo: v.get_salo() == 1,
                compacta: v.get_densidad() == 1,
                animaciones: v.get_animaciones().clamp(0, 2) as u8,
                fondo_liso: v.get_fondo() == 1,
                sin_iconos: v.get_iconos() == 1,
                buscar_al_abrir: v.get_al_abrir().clamp(0, 2) as u8,
                sin_actualizarse: v.get_propia_no() == 1,
            },
        };
        if d.guardar_ajustes(&a).is_err() {
            self.mostrar_error(Err(Aviso::new("no_se_pudo_guardar")));
        }
        self.reaplicar();
    }

    fn mostrar_error(&self, r: Result<(), Aviso>) {
        if let Some(v) = self.ventana.upgrade() {
            v.set_error(r.err().map(|a| textos::aviso(&a)).unwrap_or_default().into());
        }
    }

    fn se_ve(&self, f: &Fila, g: Grupo) -> bool {
        let en_seccion = match self.seccion {
            // Las apartadas solo salen en su sección.
            None => g != Grupo::Apartadas,
            Some(s) => s == g,
        };
        en_seccion && f.nombre.to_lowercase().contains(&self.filtro)
    }

    fn pintar(&mut self) {
        let Some(v) = self.ventana.upgrade() else { return };
        let buscando = self.cancelar.is_some();
        let Some(r) = &mut self.resultado else {
            v.set_pantalla(i32::from(buscando));
            poner(v.get_secciones(), vec![seccion(None, 0, true)], |m| v.set_secciones(m));
            v.set_sin_comprobar(Default::default());
            v.set_resumen(Default::default());
            return;
        };
        for f in &mut r.filas {
            if let Some(m) = self.marcas.get(&f.id) {
                f.marcada = *m && f.marcable;
            }
        }
        let Some(r) = &self.resultado else { return };
        let de: Vec<_> = r.filas.iter().chain(&r.apartadas).map(|f| (self.clave_icono(f), f.nombre.clone())).collect();
        self.pedir_iconos(de);
        let Some(r) = &self.resultado else { return };
        // Al vaciarse una sección, por ejemplo al excluir su última fila, se vuelve a «Todo».
        if self.seccion.is_some_and(|s| cuantas(r, s) == 0) {
            self.seccion = None;
        }
        let hay = !r.filas.is_empty() || !r.apartadas.is_empty();
        // La lista sale en cuanto contesta alguien; arriba se dice qué falta por mirar.
        let a_medias = buscando && r.estado == EstadoBusqueda::EnCurso && hay;
        v.set_pantalla(if a_medias { 3 } else if buscando { 1 } else if hay { 3 } else { 2 });
        v.set_buscando(buscando);
        v.set_vacia_titulo(t(if r.todo_al_dia() { "cobertura.todo" } else { "ui.nada_nuevo" }).into());
        v.set_estado(
            match r.estado {
                EstadoBusqueda::Cancelada => t("ui.cancelada").to_string(),
                _ if a_medias => {
                    let faltan: Vec<_> = r.proveedores.iter().filter(|p| p.estado == EstadoProveedor::Pendiente).map(|p| p.nombre.as_str()).collect();
                    con("ui.aun_buscando", &[faltan.join(", ")])
                }
                _ => con("ui.ultimo", &[util::fecha_y_hora(r.fin.unwrap_or(r.inicio))]),
            }
            .into(),
        );
        v.set_puede_forzar(!buscando && r.proveedores.iter().any(|p| matches!(p.estado, EstadoProveedor::Correcto { reutilizado: true, .. })));
        // Al empezar a buscar, lo que contestó la vez anterior ya no cuenta.
        let contestan = if buscando && r.estado != EstadoBusqueda::EnCurso { &[][..] } else { &r.proveedores[..] };
        // Lo que no hace falta en este equipo (Spicetify sin Spotify, NVIDIA sin gráfica…) no se enseña.
        let contestan = contestan.iter().filter(|p| p.estado != EstadoProveedor::NoAplica);
        poner(v.get_proveedores(), contestan.map(proveedor).collect(), |m| v.set_proveedores(m));

        let mut secciones = vec![seccion(None, r.filas.len(), buscando || !hay)];
        let mut donde = 0;
        if !buscando {
            for g in Grupo::TODOS {
                let n = cuantas(r, g);
                if n > 0 {
                    if self.seccion == Some(g) {
                        donde = secciones.len();
                    }
                    secciones.push(seccion(Some(g), n, false));
                }
            }
        }
        poner(v.get_secciones(), secciones, |m| v.set_secciones(m));
        v.set_seccion(donde as i32);
        v.set_titulo(t(self.seccion.map_or("ui.actualizaciones", Grupo::titulo)).into());
        poner(v.get_filas(), self.filas(r), |m| v.set_filas(m));

        let mut cobertura = textos::cobertura(r);
        for a in &r.avisos {
            cobertura += " · ";
            cobertura += &textos::aviso(a);
        }
        v.set_cobertura(cobertura.into());
        unir::pintar_sin_fuente(&v, r);
        // En el lateral, corto; pero lo que falta por mirar se dice siempre y lo primero.
        let faltan: Vec<_> = r.proveedores.iter().filter(|p| p.estado.sin_respuesta()).map(|p| p.nombre.as_str()).collect();
        v.set_sin_comprobar(if faltan.is_empty() || buscando { Default::default() } else { con("ui.sin_comprobar", &[faltan.join(", ")]).into() });
        v.set_resumen(if buscando { Default::default() } else { textos::cobertura_corta(r).into() });

        let marcadas = r.filas.iter().filter(|f| f.marcada).count();
        v.set_marcadas(if marcadas > 0 { marcadas.to_string().into() } else { Default::default() });
        v.set_puede_actualizar(marcadas > 0 && !buscando && self.datos.is_some());

        // Al cerrarse, el detalle se va con lo que tenía puesto.
        let elegida = self.fila_elegida();
        v.set_detalle_abierto(elegida.is_some());
        if let Some(f) = elegida {
            v.set_detalle(self.detalle(f));
            poner(v.get_detalle_ficha(), ficha(f, r), |m| v.set_detalle_ficha(m));
            poner(v.get_detalle_acciones(), self.acciones(f), |m| v.set_detalle_acciones(m));
        }
    }

    fn acciones(&self, f: &Fila) -> Vec<AccionUi> {
        let propia = self.datos.as_ref().is_some_and(|d| d.politicas().contains_key(&f.id));
        let del_motor = f.apartada_por_motor || self.datos.is_none();
        let todas = [
            ("novedades", "ui.novedades", f.detalle.novedades_url.is_some()),
            ("posponer", "ui.posponer", !propia && !del_motor),
            ("fijar", "ui.fijar", !propia && !del_motor),
            ("excluir", "ui.excluir", !propia && !del_motor),
            ("beta", "ui.aceptar_beta", f.categoria == Categoria::Beta && !propia),
            ("quitar", "ui.quitar_politica", propia),
        ];
        todas.into_iter().filter(|x| x.2).map(|(id, texto, _)| AccionUi { id: id.into(), texto: t(texto).into(), ..Default::default() }).collect()
    }

    fn filas(&self, r: &Resultado) -> Vec<FilaUi> {
        let mut v: Vec<FilaUi> = vec![];
        for g in Grupo::TODOS {
            let todas = if g == Grupo::Apartadas { &r.apartadas } else { &r.filas };
            let filas: Vec<_> = todas.iter().filter(|f| g == Grupo::Apartadas || grupo(f) == g).filter(|f| self.se_ve(f, g)).collect();
            if filas.is_empty() {
                continue;
            }
            // En una sección, el título ya está arriba.
            if self.seccion.is_none() {
                let nombre: SharedString = t(g.titulo()).into();
                v.push(FilaUi { accesible: nombre.clone(), nombre, cabecera: true, orden: v.len() as i32, ..Default::default() });
            }
            let ultima = filas.len() - 1;
            for (i, f) in filas.into_iter().enumerate() {
                let mut fila = self.fila_ui(f);
                (fila.primera, fila.ultima, fila.orden) = (i == 0, i == ultima, v.len() as i32);
                if g == Grupo::Apartadas {
                    (fila.marcable, fila.marcada) = (false, false);
                }
                v.push(fila);
            }
        }
        v
    }

    fn fila_ui(&self, f: &Fila) -> FilaUi {
        let (de, a) = versiones(f);
        let categoria = de_codigo("categoria", &f.categoria);
        let riesgo = de_codigo("riesgo", &f.riesgo);
        let nota = notas(f).join(" · ");
        let mut accesible = con("ui.fila_accesible", &[&f.nombre, &de, &a, &categoria, &riesgo]);
        for extra in [(f.marcada).then(|| t("ui.marcada")), (!nota.is_empty()).then_some(nota.as_str())].into_iter().flatten() {
            accesible += ", ";
            accesible += extra;
        }
        FilaUi {
            id: f.id.as_str().into(),
            nombre: f.nombre.as_str().into(),
            versiones: a_la_vista(f.instalada.as_deref(), f.disponible.as_deref()).into(),
            categoria: categoria.into(),
            riesgo: riesgo.into(),
            nivel: nivel(f.riesgo),
            nota: nota.into(),
            accesible: accesible.into(),
            marcar: con("ui.marcar_esta", &[&f.nombre]).into(),
            boton: match f.accion {
                Accion::AbrirApp(d) => boton(d),
                _ => Default::default(),
            },
            inicial: inicial(&f.nombre),
            icono: simbolo(f.tipo),
            tono: tono(&f.nombre, f.tipo),
            imagen: self.iconos.chico(self.clave_icono(f)),
            marcada: f.marcada,
            marcable: f.marcable,
            elegida: self.elegida.as_deref() == Some(&f.id),
            ..Default::default()
        }
    }

    fn detalle(&self, f: &Fila) -> DetalleUi {
        let (instalada, disponible) = versiones(f);
        DetalleUi {
            nombre: f.nombre.as_str().into(),
            inicial: inicial(&f.nombre),
            icono: simbolo(f.tipo),
            tono: tono(&f.nombre, f.tipo),
            imagen: self.iconos.grande(self.clave_icono(f)),
            instalada: instalada.into(),
            disponible: disponible.into(),
            riesgo: de_codigo("riesgo", &f.riesgo).into(),
            nivel: nivel(f.riesgo),
            nota: notas(f).join("\n").into(),
            descripcion: f.detalle.descripcion.clone().unwrap_or_default().into(),
        }
    }

    fn clave_icono(&self, f: &Fila) -> Option<String> {
        let v = self.ventana.upgrade()?;
        // «Iconos de los programas: No» en Ajustes: inicial sobre un color, sin pedir nada.
        if v.get_iconos() == 1 {
            return None;
        }
        let portables = v.get_portables();
        nucleo::iconos::de_fila(f, portables.trim())
    }
}

/// En qué parte de la lista va cada fila.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grupo {
    Lista,
    /// No la puede instalar ACTUALISALO: se hace desde su app o desde su página.
    AMano,
    Saltos,
    Dudosas,
    Apartadas,
}

impl Grupo {
    const TODOS: [Self; 5] = [Self::Lista, Self::AMano, Self::Saltos, Self::Dudosas, Self::Apartadas];

    fn id(self) -> &'static str {
        match self {
            Self::Lista => "lista",
            Self::AMano => "a_mano",
            Self::Saltos => "saltos",
            Self::Dudosas => "dudosas",
            Self::Apartadas => "apartadas",
        }
    }
    fn titulo(self) -> &'static str {
        match self {
            Self::Lista => "ui.grupo_actualizaciones",
            Self::AMano => "ui.grupo_a_mano",
            Self::Saltos => "ui.grupo_saltos",
            Self::Dudosas => "ui.grupo_dudosos",
            Self::Apartadas => "ui.grupo_apartadas",
        }
    }
    /// Símbolo de «Segoe Fluent Icons» y color.
    fn aspecto(self) -> (&'static str, u32) {
        match self {
            Self::Lista => ("\u{e896}", 0x1f8f43),
            Self::AMano => ("\u{e8a7}", 0x6a4be0),
            Self::Saltos => ("\u{e7ba}", 0xc93c1e),
            Self::Dudosas => ("\u{e897}", 0xa86500),
            Self::Apartadas => ("\u{e7b8}", 0x47617f),
        }
    }
}

fn grupo(f: &Fila) -> Grupo {
    match f.estado {
        Estado::SaltoDeRama => Grupo::Saltos,
        Estado::Dudoso => Grupo::Dudosas,
        Estado::Actualizacion if f.marcable => Grupo::Lista,
        Estado::Actualizacion => Grupo::AMano,
    }
}

fn cuantas(r: &Resultado, g: Grupo) -> usize {
    match g {
        Grupo::Apartadas => r.apartadas.len(),
        _ => r.filas.iter().filter(|f| grupo(f) == g).count(),
    }
}

/// `sola`: todavía no hay grupos entre los que elegir.
fn seccion(g: Option<Grupo>, n: usize, sola: bool) -> SeccionUi {
    let (icono, tono) = g.map_or((if sola { "\u{e896}" } else { "\u{e71d}" }, 0x0a66f0), Grupo::aspecto);
    SeccionUi {
        id: g.map_or("todo", Grupo::id).into(),
        nombre: t(g.map_or(if sola { "ui.actualizaciones" } else { "ui.todo" }, Grupo::titulo)).into(),
        cuantas: if sola { Default::default() } else { n.to_string().into() },
        icono: icono.into(),
        tono: color(tono),
    }
}

/// Cambia solo lo que es distinto: así la lista no salta y las casillas se animan.
fn poner<M: Clone + PartialEq + 'static>(actual: ModelRc<M>, nuevo: Vec<M>, estrenar: impl FnOnce(ModelRc<M>)) {
    let Some(m) = actual.as_any().downcast_ref::<VecModel<M>>() else {
        return estrenar(ModelRc::new(VecModel::from(nuevo)));
    };
    while m.row_count() > nuevo.len() {
        m.remove(m.row_count() - 1);
    }
    for (i, x) in nuevo.into_iter().enumerate() {
        match m.row_data(i) {
            Some(y) if y == x => {}
            Some(_) => m.set_row_data(i, x),
            None => m.push(x),
        }
    }
}

/// Un momento después, cuando el hilo que ha trabajado ya ha terminado.
fn soltar_memoria() {
    slint::Timer::single_shot(std::time::Duration::from_secs(2), util::soltar_memoria);
}

fn color(rgb: u32) -> Color {
    Color::from_argb_encoded(0xff00_0000 | rgb)
}

/// «Google Chrome» se busca por la C, no por la G.
fn inicial(nombre: &str) -> SharedString {
    const MARCAS: [&str; 8] = ["Microsoft ", "Google ", "Logitech ", "Corsair ", "NVIDIA ", "Razer ", "MSI ", "Adobe "];
    let propio = MARCAS.iter().find_map(|m| nombre.strip_prefix(m)).unwrap_or(nombre);
    propio.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default().into()
}

/// Windows y los drivers no tienen icono propio: un símbolo de «Segoe Fluent Icons» en vez de la inicial.
fn simbolo(t: Tipo) -> SharedString {
    match t {
        Tipo::Programa => "",
        Tipo::Sistema => "\u{e770}",
        Tipo::Driver | Tipo::Firmware => "\u{e950}",
    }
    .into()
}

/// Siempre el mismo color para el mismo nombre. Todos se leen con letra blanca encima.
fn tono(nombre: &str, tipo: Tipo) -> Color {
    match tipo {
        Tipo::Programa => {}
        Tipo::Sistema => return color(0x0078d4),
        Tipo::Driver | Tipo::Firmware => return color(0x47617f),
    }
    const TONOS: [u32; 10] = [0x0078d4, 0xd93f33, 0x2f67ba, 0x0a7fb8, 0x6a4f8f, 0x168a41, 0x4f7d00, 0x8a6a00, 0xb83280, 0x5460e6];
    let suma = nombre.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into()));
    color(TONOS[suma as usize % TONOS.len()])
}

fn nivel(r: Riesgo) -> i32 {
    match r {
        Riesgo::Bajo => 0,
        Riesgo::Medio => 1,
        Riesgo::Alto => 2,
    }
}

fn boton(d: Destino) -> SharedString {
    match d {
        // Si no se encuentra la app se abre la página oficial, y el botón lo dice.
        Destino::NvidiaApp if !abrir::abre_la_app(d) => t("ui.abrir.nvidia_web").into(),
        Destino::Icue if !abrir::abre_la_app(d) => t("ui.abrir.icue_web").into(),
        Destino::RazerSynapse if !abrir::abre_la_app(d) => t("ui.abrir.razer_web").into(),
        _ => de_codigo("ui.abrir", &d).into(),
    }
}

fn proveedor(p: &InformeProveedor) -> ProveedorUi {
    let mut texto = textos::estado_proveedor(p);
    for a in &p.avisos {
        texto += ". ";
        texto += &textos::aviso(a);
    }
    let fallo = p.estado.es_fallo() && p.estado != EstadoProveedor::Cancelado;
    let nivel = match p.estado {
        EstadoProveedor::Correcto { .. } => 1,
        _ if p.estado.es_fallo() => 3,
        _ => 0,
    };
    ProveedorUi { id: p.id.as_str().into(), texto: texto.into(), nivel, boton: p.abre_app.filter(|_| fallo).map(boton).unwrap_or_default() }
}

/// En la lista solo lo que se sabe: Windows Update no da versiones y la Store no dice la nueva.
fn a_la_vista(de: Option<&str>, a: Option<&str>) -> String {
    match (de, a) {
        (Some(de), Some(a)) => con("ui.de_a", &[de, a]),
        (Some(de), None) => con("ui.tienes_la", &[de]),
        (None, Some(a)) => con("ui.sale_la", &[a]),
        (None, None) => String::new(),
    }
}

fn versiones(f: &Fila) -> (String, String) {
    let o = |v: &Option<String>| v.clone().unwrap_or_else(|| t("ui.desconocida").into());
    (o(&f.instalada), o(&f.disponible))
}

fn notas(f: &Fila) -> Vec<String> {
    f.apartada_por_usuario.iter().chain(&f.motivo).chain(&f.avisos).map(textos::aviso).collect()
}

/// Todo lo que se sabe; lo que no, se dice que es desconocido.
fn ficha(f: &Fila, r: &Resultado) -> Vec<DatoUi> {
    let d = &f.detalle;
    let desconocido = || t("ui.desconocido").to_string();
    let si_no = |v: Option<bool>| v.map(|b| t(if b { "detalle.si" } else { "detalle.no" }).to_string()).unwrap_or_else(desconocido);
    let tamano = match d.tamano.map(textos::tamano) {
        Some(x) if d.tamano_es_maximo => con("detalle.tamano_maximo", &[x]),
        Some(x) => x,
        None => desconocido(),
    };
    let metodo = match &d.metodo {
        Some(m) if textos::existe(&format!("metodo.{m}")) => t(&format!("metodo.{m}")).to_string(),
        Some(m) => m.clone(),
        None => desconocido(),
    };
    [
        ("detalle.importancia", de_codigo("categoria", &f.categoria)),
        ("detalle.fabricante", f.fabricante.clone().unwrap_or_else(desconocido)),
        ("detalle.fuente", r.proveedores.iter().find(|p| p.id == f.proveedor).map(|p| p.nombre.clone()).unwrap_or_else(desconocido)),
        ("detalle.fecha", d.fecha.map(util::fecha).unwrap_or_else(desconocido)),
        ("detalle.tamano", tamano),
        ("detalle.reinicio", si_no(d.requiere_reinicio)),
        ("detalle.cerrar", si_no(d.requiere_cerrar)),
        ("detalle.admin", si_no(d.requiere_admin)),
        ("detalle.compatible", si_no(d.compatible)),
        ("detalle.metodo", metodo),
        ("detalle.identidad", de_codigo("confianza", &f.confianza)),
    ]
    .into_iter()
    .map(|(nombre, valor)| DatoUi { nombre: t(nombre).into(), valor: valor.into() })
    .collect()
}
