//! Dibuja cada pantalla con el mismo motor que la app, sin abrir ninguna ventana, y la maneja con
//! ratón y teclado. Las imágenes quedan en `target/capturas`. Todo son datos de ejemplo.

use super::*;
use nucleo::actualizar::Desenlace;
use nucleo::iconos::de_archivo;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{Image, LogicalPosition, PhysicalSize, Rgb8Pixel};
use std::cell::Cell;
use std::fmt::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

struct Sistema {
    ventana: Rc<MinimalSoftwareWindow>,
    reloj: Rc<Cell<Duration>>,
}

impl Platform for Sistema {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.ventana.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.reloj.get()
    }
}

struct Banco {
    v: Ventana,
    lienzo: Rc<MinimalSoftwareWindow>,
    reloj: Rc<Cell<Duration>>,
    pixeles: Vec<Rgb8Pixel>,
    ancho: u32,
    alto: u32,
    carpeta: PathBuf,
    medidas: String,
}

impl Banco {
    fn new(carpeta: &str) -> Self {
        let (lienzo, reloj) = (MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer), Rc::new(Cell::default()));
        slint::platform::set_platform(Box::new(Sistema { ventana: lienzo.clone(), reloj: reloj.clone() })).unwrap();
        let carpeta = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target").join(carpeta);
        let _ = std::fs::remove_dir_all(&carpeta);
        std::fs::create_dir_all(&carpeta).unwrap();
        let v = Ventana::new().unwrap();
        conectar(&v, Some(Datos::abrir(&carpeta.join("datos")).unwrap()));
        v.show().unwrap();
        let mut b = Self { v, lienzo, reloj, pixeles: vec![], ancho: 0, alto: 0, carpeta, medidas: String::new() };
        b.medir(1180, 780);
        b
    }

    fn medir(&mut self, ancho: u32, alto: u32) {
        (self.ancho, self.alto) = (ancho, alto);
        self.pixeles = vec![Rgb8Pixel::default(); (ancho * alto) as usize];
        self.lienzo.set_size(PhysicalSize::new(ancho, alto));
        self.lienzo.window().request_redraw();
        self.espera(900);
    }

    /// Deja pasar el tiempo como en la app, a 60 imágenes por segundo. Devuelve cuántas ha pintado.
    fn espera(&mut self, ms: u64) -> usize {
        let mut pintadas = 0;
        for _ in 0..ms.div_ceil(16) {
            self.reloj.set(self.reloj.get() + Duration::from_millis(16));
            slint::platform::update_timers_and_animations();
            let (pixeles, ancho) = (&mut self.pixeles, self.ancho as usize);
            pintadas += usize::from(self.lienzo.draw_if_needed(|r| {
                r.render(pixeles, ancho);
            }));
        }
        pintadas
    }

    fn foto(&self, nombre: &str) {
        let fila = (self.ancho * 3).next_multiple_of(4);
        let peso = fila * self.alto;
        let mut f = b"BM".to_vec();
        for n in [54 + peso, 0, 54, 40, self.ancho, self.alto, 1 | 24 << 16, 0, peso, 0, 0, 0, 0] {
            f.extend(n.to_le_bytes());
        }
        for linea in self.pixeles.chunks(self.ancho as usize).rev() {
            let antes = f.len();
            f.extend(linea.iter().flat_map(|p| [p.b, p.g, p.r]));
            f.resize(antes + fila as usize, 0);
        }
        std::fs::write(self.carpeta.join(format!("{nombre}.bmp")), f).unwrap();
    }

    fn raton(&mut self, x: f32, y: f32) {
        self.lienzo.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
    }

    fn clic(&mut self, x: f32, y: f32) {
        let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
        self.raton(x, y);
        self.lienzo.window().dispatch_event(WindowEvent::PointerPressed { position, button });
        self.espera(120);
        self.lienzo.window().dispatch_event(WindowEvent::PointerReleased { position, button });
        self.espera(500);
    }

    fn tecla(&mut self, texto: impl Into<SharedString>) {
        let text: SharedString = texto.into();
        self.lienzo.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.lienzo.window().dispatch_event(WindowEvent::KeyReleased { text });
        self.espera(32);
    }

    /// Cuánto se tarda en pintar, de media. La compilación de pruebas es más lenta que la buena.
    fn cronometrar(&mut self, que: &str, mut cambia: impl FnMut(&mut Self, usize)) {
        let mut total = Duration::ZERO;
        for i in 0..30 {
            cambia(self, i);
            let antes = Instant::now();
            self.espera(16);
            total += antes.elapsed();
        }
        writeln!(self.medidas, "{que}: {:.1} ms", total.as_secs_f64() * 1000.0 / 30.0).unwrap();
    }
}

fn fila(nombre: &str, de: &str, a: &str, estado: Estado, categoria: Categoria, riesgo: Riesgo, accion: Accion, avisos: &[&str]) -> Fila {
    let marcable = accion == Accion::Actualizar && estado != Estado::Dudoso;
    Fila {
        id: format!("winget:{nombre}"),
        proveedor: "winget".into(),
        nombre: nombre.into(),
        instalada: (!de.is_empty()).then(|| de.into()),
        disponible: (!a.is_empty()).then(|| a.into()),
        tipo: Tipo::Programa,
        estado,
        categoria,
        riesgo,
        confianza: Confianza::CodigoDeProducto,
        fabricante: Some("Ejemplo, S. A.".into()),
        clave_instalado: Some(format!("hkcu:ejemplo-{nombre}")),
        accion,
        marcable,
        marcada: marcable && riesgo == Riesgo::Bajo && estado == Estado::Actualizacion,
        motivo: None,
        apartada_por_usuario: None,
        apartada_por_motor: false,
        avisos: avisos.iter().map(|c| Aviso::con(c, "1.3.9")).collect(),
        ancla: None,
        detalle: Detalle {
            novedades_url: Some("https://example.com/".into()),
            tamano: Some(161_480_704),
            requiere_reinicio: Some(false),
            metodo: Some("exe".into()),
            ..Default::default()
        },
    }
}

fn ejemplo() -> Resultado {
    use {Accion::*, Categoria::*, Estado::*, Riesgo::*};
    let mut filas = vec![
        fila("Actualización acumulativa de seguridad para Windows 11 (KB5072033)", "", "26300.8246", Actualizacion, SeguridadCritica, Bajo, Actualizar, &["reinicio"]),
        fila("Google Chrome", "148.0.7778", "149.0.7842", Actualizacion, Importante, Bajo, Actualizar, &[]),
        fila("qBittorrent", "5.2.1", "5.2.3", Actualizacion, Recomendada, Bajo, Actualizar, &[]),
        fila("Flutter", "3.50.2", "3.50.3", Actualizacion, Recomendada, Bajo, Actualizar, &[]),
        fila("Logitech G HUB", "2026.7.1", "2026.8.1032159", Actualizacion, Recomendada, Bajo, Actualizar, &["fabricante_corta"]),
        fila("OBS Studio", "32.0.4", "32.1.0", Actualizacion, Recomendada, Bajo, Actualizar, &[]),
        fila("Spotify", "1.3.9", "1.3.13", Actualizacion, Opcional, Medio, Actualizar, &["spicetify_incompatible"]),
        fila("Driver de NVIDIA", "591.44", "591.59", Actualizacion, Recomendada, Medio, AbrirApp(Destino::NvidiaApp), &[]),
        fila("Corsair iCUE 5", "5.31.112", "5.54.46", Actualizacion, Recomendada, Bajo, AbrirApp(Destino::Icue), &["fabricante_se_actualiza_sola"]),
        fila("Rufus", "4.11", "4.16", Actualizacion, Manual, Bajo, Ninguna, &["portables_a_mano"]),
        fila("MySQL Server", "8.0.44", "8.4.7", SaltoDeRama, Manual, Alto, Actualizar, &["salto_de_rama"]),
        fila("Discord", "2.0.101652", "1.0.9274", Dudoso, Manual, Medio, Actualizar, &["no_comparable"]),
        fila("Razer Synapse", "4.0.896", "", Dudoso, Manual, Medio, AbrirApp(Destino::RazerSynapse), &["disponible_desconocida"]),
    ];
    filas[0].tipo = Tipo::Sistema;
    filas[7].tipo = Tipo::Driver;
    let mut apartada = fila("Steam", "3.4", "3.5", Actualizacion, Opcional, Bajo, Ninguna, &[]);
    apartada.apartada_por_usuario = Some(Aviso::new("excluida"));
    let proveedor = |id: &str, nombre: &str, estado| InformeProveedor { id: id.into(), nombre: nombre.into(), estado, milisegundos: Some(900), abre_app: Some(Destino::Store), avisos: vec![] };
    let bien = || EstadoProveedor::Correcto { momento: 1_797_500_000, reutilizado: true };
    Resultado {
        formato: FORMATO,
        inicio: 1_797_500_000,
        fin: Some(1_797_500_030),
        estado: EstadoBusqueda::Completa,
        filas,
        apartadas: vec![apartada],
        proveedores: vec![
            proveedor("winget", "WinGet", bien()),
            proveedor("windows", "Windows Update", bien()),
            proveedor("store", "Microsoft Store", EstadoProveedor::TiempoAgotado),
            proveedor("nvidia", "NVIDIA", bien()),
            proveedor("flutter", "Flutter", bien()),
            proveedor("portables", "Portables", EstadoProveedor::NoAplica),
        ],
        cobertura: Cobertura { comprobados: 128, sin_fuente: 66, dudosos: 2, sin_comprobar: 9, fallos: vec!["Microsoft Store".into()], ..Default::default() },
        inventario: Default::default(),
        avisos: vec![],
    }
}

fn paso(nombre: &str, fin: Option<Desenlace>, estado: &str, nivel: i32) -> PasoUi {
    let estado = fin.map_or(estado.to_string(), |d| de_codigo("desenlace", &d));
    PasoUi { id: nombre.into(), nombre: nombre.into(), versiones: "De 148.0.7778 a 149.0.7842".into(), estado: estado.into(), nivel, inicial: inicial(nombre), tono: tono(nombre, Tipo::Programa), imagen: icono_de(nombre), ..Default::default() }
}

/// Iconos de programas que hay en cualquier Windows, como si fueran los de algunos del ejemplo.
fn poner_iconos(escala: f32) {
    let de = [("Google Chrome", "explorer.exe"), ("OBS Studio", r"System32\mmc.exe"), ("Spotify", "regedit.exe"), ("MySQL Server", r"System32\cmd.exe")];
    let leer = |archivo: &str| iconos::Iconos::lados(escala).map(|l| de_archivo(&PathBuf::from(r"C:\Windows").join(archivo), 0, l).unwrap()).to_vec();
    con_app(|a| {
        a.cambiar_escala(escala);
        a.recibir_iconos(escala, de.iter().map(|(n, archivo)| (format!("hkcu:ejemplo-{n}"), leer(archivo))).collect());
    });
}

fn icono_de(nombre: &str) -> Image {
    con_app(|a| a.iconos.chico(Some(format!("hkcu:ejemplo-{nombre}"))))
}

fn visibles(v: &Ventana) -> Vec<String> {
    v.get_filas().iter().filter(|f| !f.cabecera).map(|f| f.nombre.to_string()).collect()
}

#[test]
fn se_dibuja_y_se_maneja() {
    let mut b = Banco::new("capturas");
    let pon = |r: Option<Resultado>| {
        con_app(|a| {
            (a.resultado, a.cancelar, a.elegida, a.seccion) = (r, None, None, None);
            a.filtro.clear();
            a.marcas.clear();
            a.pintar();
        })
    };

    poner_iconos(1.0);
    for (tema, oscuro) in [("claro", false), ("oscuro", true)] {
        b.v.invoke_poner_tema(oscuro);
        b.medir(1180, 780);
        b.v.set_vista(0);
        pon(None);
        b.raton(700.0, 470.0);
        b.espera(900);
        b.foto(&format!("1-inicio-{tema}"));

        let mut a_medias = ejemplo();
        a_medias.estado = EstadoBusqueda::EnCurso;
        a_medias.proveedores[1].estado = EstadoProveedor::Pendiente;
        con_app(|a| {
            (a.resultado, a.cancelar) = (Some(a_medias), Some(Cancelacion::default()));
            a.pintar();
        });
        b.espera(500);
        b.foto(&format!("2-buscando-{tema}"));

        pon(Some(ejemplo()));
        b.v.invoke_anima();
        b.raton(740.0, 330.0);
        b.espera(220);
        b.foto(&format!("3-llegando-{tema}"));
        b.espera(900);
        b.foto(&format!("3-lista-{tema}"));

        b.v.set_propia_titulo(con("ui.propia_lista", &["0.4.0"]).into());
        b.v.set_propia_nota(t("ui.propia_al_cerrar").into());
        b.v.set_propia_lista(true);
        b.espera(500);
        b.foto(&format!("9-propia-{tema}"));
        pon(None);
        b.espera(500);
        b.foto(&format!("9-propia-vacia-{tema}"));
        pon(Some(ejemplo()));
        b.v.set_vista(1);
        b.medir(1180, 1700);
        b.espera(500);
        b.foto(&format!("9-propia-ajustes-{tema}"));
        b.v.set_vista(0);
        b.medir(1180, 780);
        b.v.set_propia_titulo(con("ui.propia_ya", &["0.4.0"]).into());
        b.v.set_propia_nota("• Se actualiza sola\n• Diseño nuevo con Salo\n• Un solo clic para actualizar".into());
        b.v.set_propia_lista(false);
        b.espera(500);
        b.foto(&format!("9-novedades-{tema}"));
        b.medir(720, 460);
        b.foto(&format!("9-novedades-minima-{tema}"));
        b.medir(1180, 780);
        b.v.set_propia_titulo(Default::default());
        b.espera(500);

        b.v.invoke_elegir("winget:Spotify".into());
        b.espera(160);
        b.foto(&format!("4-abriendo-{tema}"));
        b.espera(600);
        b.foto(&format!("4-detalle-{tema}"));
        b.v.invoke_elegir("".into());
        b.espera(600);

        for (vista, nombre) in [(1, "5-ajustes"), (4, "6-comprobado"), (5, "7-avisar")] {
            b.v.set_vista(vista);
            b.espera(1000);
            b.foto(&format!("{nombre}-{tema}"));
        }
        // Ajustes enteros, con alto de sobra.
        b.v.set_vista(1);
        b.medir(1180, 1600);
        b.espera(300);
        b.foto(&format!("5b-ajustes-todo-{tema}"));
        b.medir(720, 1400);
        b.espera(300);
        b.foto(&format!("5c-ajustes-estrecha-{tema}"));
        b.medir(1180, 780);
        // Unir a mano: alto de sobra para verlo entero.
        let filas = |v: &[(&str, &str)]| ModelRc::new(VecModel::from(v.iter().map(|(id, t)| AccionUi { id: (*id).into(), texto: (*t).into(), ..Default::default() }).collect::<Vec<_>>()));
        b.v.set_enlaces(filas(&[("e", "Microsoft Edge → Microsoft.Edge")]));
        b.v.set_sin_fuente(filas(&[("r", "RTX Encore Hub"), ("v", "Voicemod"), ("w", "Wand")]));
        b.v.set_en_winget(filas(&[("Voicemod.Voicemod", "Voicemod · Voicemod.Voicemod")]));
        b.v.set_elegido(con("ui.unir_elegido", &["RTX Encore Hub"]).into());
        b.v.set_texto_github("https://github.com/SilyNoMeta/rtx-encore-hub".into());
        b.v.set_nota_winget(con("ui.unido_github", &["2.7.0"]).into());
        b.medir(1180, 1500);
        b.foto(&format!("6b-unir-{tema}"));
        b.v.set_enlaces(Default::default());
        b.v.set_sin_fuente(Default::default());
        b.v.set_en_winget(Default::default());
        b.v.set_elegido(Default::default());
        b.v.set_texto_github(Default::default());
        b.v.set_nota_winget(Default::default());
        b.medir(1180, 780);

        // La revisión, con una app abierta y una dudosa. También estrecha: los dos botones tienen que caber.
        let mut dudas = vec![
            paso("Telegram Desktop", None, &con("ui.lote_abierta", &["Telegram.exe"]), 3),
            paso("Android Studio", None, t("ui.lote_dudosa"), 3),
            paso("Git", None, "", 0),
        ];
        for d in &mut dudas {
            (d.marcada, d.marcar) = (true, "Incluir".into());
        }
        (dudas[0].primera, dudas[2].ultima) = (true, true);
        b.v.set_lote_titulo(t("ui.lote_revisar").into());
        b.v.set_lote_nota(format!("{}\n{}", t("ui.lote_revisar_abiertas"), t("ui.lote_permiso")).into());
        b.v.set_lote_filas(ModelRc::new(VecModel::from(dudas)));
        b.v.set_lote_extra(t("ui.lote_sin_cerrar").into());
        b.v.set_lote_aceptar(con("ui.lote_cerrar_y_empezar", &["35"]).into());
        b.v.set_lote_cerrar(t("ui.volver").into());
        b.v.set_vista(2);
        b.espera(900);
        b.foto(&format!("7a-revisar-{tema}"));
        b.medir(720, 460);
        b.foto(&format!("7a-revisar-minima-{tema}"));
        b.medir(1180, 780);
        b.v.set_lote_extra(Default::default());
        b.v.set_lote_aceptar(Default::default());

        b.v.set_lote_titulo(con("ui.lote_en_marcha", &["1", "4"]).into());
        b.v.set_lote_nota(t("ui.lote_si_espera").into());
        b.v.set_lote_cerrar(t("ui.lote_cancelar").into());
        let mut pasos = vec![
            paso("Windows 11", Some(Desenlace::PendienteDeReiniciar), "", 1),
            paso("Google Chrome", None, "Instalando 45 %", 2),
            paso("OBS Studio", Some(Desenlace::Fallida), "", 3),
            paso("qBittorrent", None, "En espera", 0),
        ];
        pasos[2].estado = format!("{}. {}", pasos[2].estado, t("aviso.instalacion_ambigua")).into();
        (pasos[0].primera, pasos[3].ultima) = (true, true);
        b.v.set_lote_filas(ModelRc::new(VecModel::from(pasos)));
        b.v.set_isla(IslaUi { visible: true, nombre: "Google Chrome".into(), texto: con("ui.isla_problemas", &[&con("ui.isla", &["3", "4"]), "1"]).into(), inicial: "C".into(), tono: tono("Google Chrome", Tipo::Programa), imagen: icono_de("Google Chrome"), icono: Default::default(), hechas: 2, fallidas: 1, total: 4 });
        b.v.set_vista(2);
        b.espera(1400);
        b.foto(&format!("7-actualizando-{tema}"));
        b.v.set_isla(Default::default());

        b.v.set_vista(0);
        b.medir(720, 460);
        b.foto(&format!("8-minima-{tema}"));
        b.v.invoke_elegir("winget:Spotify".into());
        b.espera(700);
        b.foto(&format!("8-minima-detalle-{tema}"));
        b.v.invoke_elegir("".into());
    }

    // A 150 %, lo normal en un portátil.
    b.lienzo.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    poner_iconos(1.5);
    b.medir(1620, 1110);
    b.foto("9-escala-150");
    b.v.invoke_elegir("winget:Spotify".into());
    b.espera(700);
    b.foto("9-escala-150-detalle");
    b.v.invoke_elegir("".into());
    b.lienzo.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    poner_iconos(1.0);
    b.medir(1180, 780);

    // A gusto: otro color, lista compacta, fondo liso y sin Salo. Después, como estaba.
    b.v.set_vista(0);
    b.v.invoke_poner_tema(false);
    pon(Some(ejemplo()));
    (b.v.set_acento(2), b.v.set_densidad(1), b.v.set_fondo(1), b.v.set_salo(1));
    b.espera(600);
    b.foto("c-a-tu-gusto");
    b.v.set_tema(2);
    b.espera(300);
    b.foto("c-a-tu-gusto-oscuro");
    // Animaciones mínimas: al cambiar de sección, las filas no entran una a una (800 ms) ni se desliza
    // nada; solo quedan cambios de color cortos, de 200 ms como mucho.
    b.v.set_animaciones(2);
    b.v.invoke_ir("a_mano".into());
    b.espera(300);
    assert_eq!(b.espera(1000), 0, "con animaciones mínimas algo sigue moviéndose");
    b.v.invoke_ir("todo".into());
    (b.v.set_acento(0), b.v.set_densidad(0), b.v.set_fondo(0), b.v.set_salo(0), b.v.set_tema(0), b.v.set_animaciones(0));
    b.espera(1000);

    // Lo elegido en Ajustes queda guardado; «Restablecer» no toca cuándo se busca.
    let guardados = |b: &Banco| Datos::abrir(&b.carpeta.join("datos")).unwrap().ajustes().ventana;
    let puestas = politicas::Preferencias { tema: 1, acento: 3, sin_salo: true, compacta: true, animaciones: 2, fondo_liso: true, sin_iconos: true, buscar_al_abrir: 2, sin_actualizarse: true };
    poner_preferencias(&b.v, &puestas);
    b.v.invoke_ajustes_cambiados();
    assert_eq!(guardados(&b), puestas);
    b.v.invoke_restablecer();
    assert_eq!(guardados(&b), politicas::Preferencias { buscar_al_abrir: 2, sin_actualizarse: true, ..Default::default() });
    b.v.set_al_abrir(0);
    b.v.set_propia_no(0);
    b.v.invoke_ajustes_cambiados();
    // Guardar vuelve a aplicar las políticas, y las del ejemplo no están en los datos.
    pon(Some(ejemplo()));
    b.espera(1000);

    // Quieta no gasta: ni una imagen nueva.
    b.espera(1500);
    assert_eq!(b.espera(2000), 0, "algo se mueve con la app quieta");

    // Cambiar el tema obliga a pintarlo entero.
    b.cronometrar("Pintarlo todo", |b, i| b.v.invoke_poner_tema(i % 2 == 0));
    b.cronometrar("Mover el ratón por la lista", |b, i| b.raton(500.0 + 12.0 * i as f32, 300.0 + 6.0 * i as f32));
    b.cronometrar("Mover el ratón por el lateral", |b, i| b.raton(40.0 + 6.0 * i as f32, 200.0 + 12.0 * i as f32));
    std::fs::write(b.carpeta.join("medidas.txt"), &b.medidas).unwrap();

    // Marcar por grupos solo toca lo que se ve.
    assert_eq!(b.v.get_marcadas(), "6");
    b.v.invoke_filtrar("obs".into());
    assert_eq!(visibles(&b.v), ["OBS Studio"]);
    b.v.invoke_marcar_grupo("nada".into());
    assert_eq!(b.v.get_marcadas(), "5", "las que no se ven siguen marcadas");
    b.v.invoke_filtrar("".into());
    b.v.invoke_marcar_grupo("nada".into());
    assert!(b.v.get_marcadas().is_empty() && !b.v.get_puede_actualizar());
    b.v.invoke_marcar_grupo("todo".into());
    assert_eq!(b.v.get_marcadas(), "7", "ni cambios grandes ni dudosas");

    // Lo que falta por comprobar se dice siempre.
    assert!(b.v.get_sin_comprobar().contains("Microsoft Store"));

    // Secciones.
    b.v.invoke_ir("a_mano".into());
    assert_eq!(visibles(&b.v), ["Driver de NVIDIA", "Corsair iCUE 5", "Rufus"]);
    b.v.invoke_ir("apartadas".into());
    assert_eq!(visibles(&b.v), ["Steam"]);
    b.v.invoke_ir("todo".into());
    assert_eq!(visibles(&b.v).len(), 13);

    // Con el ratón: la primera fila abre su detalle y su casilla la desmarca.
    b.espera(1000);
    b.foto("a-antes-del-clic");
    b.clic(600.0, 225.0);
    assert!(b.v.get_detalle_abierto(), "un clic en la fila abre el detalle");
    b.foto("a-tras-el-clic");
    // Con el teclado: Escape lo cierra.
    b.tecla(Key::Escape);
    assert!(!b.v.get_detalle_abierto(), "Escape cierra el detalle");
    b.tecla(" ");
    assert_eq!(b.v.get_marcadas(), "6", "la barra espaciadora marca y desmarca");
    b.tecla(Key::Tab);
    b.espera(300);
    b.foto("b-teclado");
    b.tecla(" ");
    assert_eq!(b.v.get_marcadas(), "7", "tras el tabulador está la casilla");

    // Los botones: «Ninguna», y después una sección del lateral.
    b.clic(575.0, 724.0);
    assert!(b.v.get_marcadas().is_empty(), "el botón «Ninguna»");
    b.clic(120.0, 185.0);
    assert_eq!(visibles(&b.v).len(), 3, "la sección «A mano»");
    b.clic(120.0, 434.0);
    assert_eq!(b.v.get_vista(), 1, "Ajustes");

    // «Invítame a un café» avisa y no cambia de pantalla. Aquí no abre el navegador.
    let veces = Rc::new(Cell::new(0));
    let suyas = veces.clone();
    b.v.on_apoyar(move || suyas.set(suyas.get() + 1));
    b.raton(120.0, 538.0);
    b.espera(500);
    b.foto("d-apoyar-encima");
    b.clic(120.0, 538.0);
    assert_eq!((veces.get(), b.v.get_vista()), (1, 1), "el botón de apoyar");

    // «Avisar de un fallo»: se escribe y se envía una sola vez lo escrito. Aquí no sale a internet.
    let cartas = Rc::new(std::cell::RefCell::new(vec![]));
    let suyas = cartas.clone();
    b.v.on_avisar(move |idea, texto, _| suyas.borrow_mut().push((idea, texto.to_string())));
    b.clic(120.0, 490.0);
    assert_eq!(b.v.get_vista(), 5, "Avisar de un fallo");
    b.espera(1000);
    b.clic(345.0, 505.0);
    assert!(cartas.borrow().is_empty(), "sin escribir nada no se envía");
    b.clic(700.0, 300.0);
    for c in ["h", "o", "l", "a"] {
        b.tecla(c);
    }
    b.clic(345.0, 505.0);
    assert_eq!(*cartas.borrow(), [(false, "hola".to_string())], "se envía lo escrito");
    b.v.set_vista(1);
    b.raton(700.0, 470.0);
    b.espera(1000);
    assert_eq!(b.espera(2000), 0, "el botón de apoyar se mueve solo");
    // Los tamaños justos: el lateral no se pisa.
    for (ancho, alto) in [(720, 460), (720, 500), (900, 600), (1180, 660)] {
        b.medir(ancho, alto);
        b.foto(&format!("d-lateral-{ancho}x{alto}"));
    }
    b.medir(1180, 780);

    // Nada de esto busca ni instala.
    con_app(|a| assert!(a.cancelar.is_none() && a.lote.is_none()));
}

/// Las fotos del README, con programas conocidos y versiones de ejemplo. No sale nada de este equipo salvo
/// los iconos. `cargo test -p ventana -- --ignored capturas_del_readme` y después `herramientas/readme.py`.
#[test]
#[ignore = "necesita los iconos de programas instalados"]
fn capturas_del_readme() {
    use {Accion::*, Categoria::*, Estado::*, Riesgo::*};
    const ESCALA: f32 = 1.5;
    let mut b = Banco::new("capturas-readme");
    b.lienzo.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: ESCALA });
    let de = |v: &str, resto: &str| PathBuf::from(std::env::var_os(v).unwrap_or_default()).join(resto);
    let discord = std::fs::read_dir(de("LOCALAPPDATA", "Discord")).into_iter().flatten().flatten().map(|e| e.path().join("Discord.exe")).find(|p| p.is_file()).unwrap_or_default();
    let programas = [
        ("Google Chrome", de("ProgramFiles", r"Google\Chrome\Application\chrome.exe")),
        ("Visual Studio Code", de("LOCALAPPDATA", r"Programs\Microsoft VS Code\Code.exe")),
        ("Discord", discord),
        ("Spotify", de("APPDATA", r"Spotify\Spotify.exe")),
        ("qBittorrent", de("ProgramFiles", r"qBittorrent\qbittorrent.exe")),
        ("Steam", de("ProgramFiles(x86)", r"Steam\steam.exe")),
        ("Git", de("ProgramFiles", r"Git\git-bash.exe")),
        ("Logitech G HUB", de("ProgramFiles", r"LGHUB\lghub.exe")),
    ];
    let iconos = programas.iter().filter_map(|(n, p)| Some((format!("hkcu:ejemplo-{n}"), iconos::Iconos::lados(ESCALA).iter().map(|l| de_archivo(p, 0, *l)).collect::<Option<Vec<_>>>()?))).collect::<Vec<_>>();
    assert_eq!(iconos.len(), programas.len(), "falta el icono de algún programa");
    con_app(|a| {
        a.cambiar_escala(ESCALA);
        a.recibir_iconos(ESCALA, iconos);
    });

    let mut r = ejemplo();
    r.filas = vec![
        fila("Actualización de seguridad para Windows 11 (KB5072033)", "", "26300.8246", Actualizacion, SeguridadCritica, Bajo, Actualizar, &["reinicio"]),
        fila("Google Chrome", "148.0.7778", "149.0.7842", Actualizacion, Importante, Bajo, Actualizar, &[]),
        fila("Visual Studio Code", "1.150.0", "1.151.1", Actualizacion, Recomendada, Bajo, Actualizar, &[]),
        fila("Discord", "1.0.9274", "1.0.9275", Actualizacion, Recomendada, Bajo, Actualizar, &[]),
        fila("Spotify", "1.3.9", "1.3.13", Actualizacion, Recomendada, Bajo, Actualizar, &[]),
        fila("qBittorrent", "5.2.1", "5.2.3", Actualizacion, Recomendada, Bajo, Actualizar, &[]),
        fila("Git", "2.55.0", "2.55.1", Actualizacion, Recomendada, Bajo, Actualizar, &[]),
        fila("Logitech G HUB", "2026.7.1", "2026.8.1", Actualizacion, Recomendada, Bajo, Actualizar, &[]),
        fila("Driver de NVIDIA", "591.44", "591.59", Actualizacion, Recomendada, Medio, AbrirApp(Destino::NvidiaApp), &[]),
        fila("MySQL Server", "8.0.44", "8.4.7", SaltoDeRama, Manual, Alto, Actualizar, &["salto_de_rama"]),
    ];
    (r.filas[0].tipo, r.filas[8].tipo) = (Tipo::Sistema, Tipo::Driver);
    r.filas[2].fabricante = Some("Microsoft Corporation".into());
    r.filas[2].detalle = Detalle { compatible: Some(true), requiere_admin: Some(false), requiere_cerrar: Some(true), fecha: Some(1_797_400_000), ..r.filas[2].detalle.clone() };
    r.apartadas.clear();
    r.proveedores.retain(|p| p.estado != EstadoProveedor::TiempoAgotado);
    r.cobertura = Cobertura { comprobados: 128, sin_fuente: 12, ..Default::default() };

    for (tema, oscuro) in [("claro", false), ("oscuro", true)] {
        b.v.invoke_poner_tema(oscuro);
        con_app(|a| {
            (a.resultado, a.elegida) = (Some(r.clone()), None);
            a.pintar();
        });
        b.v.set_vista(0);
        b.raton(700.0, 5.0);
        b.medir(1770, 1170);
        b.foto(&format!("lista-{tema}"));

        b.v.invoke_elegir("winget:Visual Studio Code".into());
        b.medir(1950, 1170);
        b.foto(&format!("detalle-{tema}"));
        b.v.invoke_elegir("".into());

        let mut pasos = vec![
            paso("Google Chrome", Some(Desenlace::Hecha), "", 1),
            paso("Visual Studio Code", None, "Instalando 45 %", 2),
            paso("Discord", None, "Descargada", 0),
            paso("Spotify", None, "Descargando 80 %", 0),
            paso("qBittorrent", None, "En espera", 0),
        ];
        for (p, f) in pasos.iter_mut().zip(&r.filas[1..]) {
            p.versiones = format!("De {} a {}", f.instalada.as_deref().unwrap_or_default(), f.disponible.as_deref().unwrap_or_default()).into();
        }
        (pasos[0].primera, pasos[4].ultima) = (true, true);
        b.v.set_lote_titulo(con("ui.lote_en_marcha", &["1", "5"]).into());
        b.v.set_lote_nota(t("ui.lote_si_espera").into());
        b.v.set_lote_cerrar(t("ui.lote_cancelar").into());
        b.v.set_lote_filas(ModelRc::new(VecModel::from(pasos)));
        b.v.set_isla(IslaUi { visible: true, nombre: "Visual Studio Code".into(), texto: con("ui.isla", &["2", "5"]).into(), imagen: icono_de("Visual Studio Code"), hechas: 1, total: 5, ..Default::default() });
        b.v.set_vista(2);
        b.medir(1770, 1170);
        b.espera(700);
        b.foto(&format!("actualizando-{tema}"));
        b.v.set_isla(Default::default());

        b.v.set_vista(1);
        b.espera(1000);
        b.foto(&format!("ajustes-{tema}"));
    }
    b.v.set_vista(0);
    for (acento, nombre) in [(1, "mar"), (2, "chicle"), (3, "bosque")] {
        b.v.set_acento(acento);
        b.v.invoke_poner_tema(acento == 2);
        b.medir(1770, 1170);
        b.foto(&format!("color-{nombre}"));
    }
}

#[test]
fn iniciales_y_colores() {
    assert_eq!(inicial("Google Chrome"), "C");
    assert_eq!(inicial("7-Zip"), "7");
    assert_eq!(inicial(""), "");
    assert_eq!(tono("OBS Studio", Tipo::Programa), tono("OBS Studio", Tipo::Programa));
    assert!(simbolo(Tipo::Programa).is_empty() && !simbolo(Tipo::Sistema).is_empty() && !simbolo(Tipo::Driver).is_empty());
}

#[test]
fn quita_la_version_para_buscar_en_winget() {
    use crate::unir::sin_version;
    assert_eq!(sin_version("RSI Launcher 2.10.3"), "RSI Launcher");
    assert_eq!(sin_version("Razer Synapse (x64)"), "Razer Synapse");
    assert_eq!(sin_version("7-Zip 24.08"), "7-Zip 24.08");
}

#[test]
fn al_revisar_solo_se_pregunta_lo_justo() {
    use crate::lote::{nada_que_decidir, pedido};
    use nucleo::actualizar::lote::{preparar, Pedido};
    use nucleo::actualizar::previo::Abierta;
    let id = |n: &str| format!("winget:{n}");
    let elegidas = vec![id("Google Chrome"), id("qBittorrent"), id("MySQL Server")];
    let mut p = preparar(&ejemplo(), &[], &Pedido { elegidas: elegidas[..2].to_vec(), ..Default::default() });
    // Lo que diga este equipo (reinicio pendiente, espacio…) no es de la prueba.
    p.avisos.clear();
    assert!(nada_que_decidir(&p), "sin dudas se empieza con un solo clic");
    p.abiertas = vec![Abierta { id: id("qBittorrent"), nombre: "qBittorrent".into(), procesos: vec!["qbittorrent.exe".into()], se_cierra: false }];
    assert!(!nada_que_decidir(&p));

    let nada = HashMap::new();
    let todo = pedido(&p, &nada, true);
    assert_eq!((todo.elegidas.len(), todo.cerrar), (2, vec![id("qBittorrent")]));
    let sin_cerrar = pedido(&p, &nada, false);
    assert_eq!((sin_cerrar.elegidas, sin_cerrar.cerrar.len()), (vec![id("Google Chrome")], 0));
    // Lo que se quita a mano ni se actualiza ni se cierra.
    let quitada = pedido(&p, &HashMap::from([(id("qBittorrent"), false)]), true);
    assert_eq!((quitada.elegidas, quitada.cerrar.len()), (vec![id("Google Chrome")], 0));

    // El salto de rama se explica siempre antes de aceptarlo.
    let mut p = preparar(&ejemplo(), &[], &Pedido { elegidas, ..Default::default() });
    p.avisos.clear();
    assert!(!nada_que_decidir(&p));
    assert_eq!(pedido(&p, &nada, true).saltos, vec![id("MySQL Server")]);
}
