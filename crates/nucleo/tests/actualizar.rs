//! Planificador, diario y ejecución de lotes con instaladores simulados.

mod comun;
use comun::*;
use nucleo::actualizar::diario::Paso;
use nucleo::actualizar::ejecutor::{Avance, Lote, Ritmo};
use nucleo::actualizar::plan::planificar;
use nucleo::actualizar::*;
use nucleo::datos::Datos;
use nucleo::modelo::*;
use nucleo::proveedores::Cancelacion;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ---------- Planificador ----------

fn filas() -> (Vec<Instalado>, Vec<Fila>) {
    let mut usuario = programa("b", "De usuario", "1.0", "");
    usuario.ambito = Ambito::Usuario;
    let inv = vec![programa("a", "De equipo", "1.0", ""), usuario, programa("c", "MySQL Server 8.0", "8.0.36", ""), programa("d", "App Installer", "1.0", "")];
    let r = con_winget(
        &inv,
        vec![
            candidato("Microsoft.AppInstaller", "d", "1.0", "1.1", true),
            candidato("X.Equipo", "a", "1.0", "1.1", true),
            candidato("X.Usuario", "b", "1.0", "1.1", true),
            candidato("Oracle.MySQL", "c", "8.0.36", "8.4.0", true),
        ],
    );
    (inv, r.filas)
}

fn ids(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn ordena_por_fases() {
    let (inv, f) = filas();
    let p = planificar(&f, &inv, &ids(&["winget:Microsoft.AppInstaller", "winget:X.Equipo", "winget:X.Usuario", "winget:X.Equipo"]), &[]);
    assert_eq!(p.ordenes.iter().map(|o| o.paquete.as_str()).collect::<Vec<_>>(), ["X.Usuario", "X.Equipo", "Microsoft.AppInstaller"]);
    assert!(p.rechazadas.is_empty());
    assert_eq!(p.ordenes[0].ambito, Ambito::Usuario);
    let mut driver = p.ordenes[1].clone();
    driver.tipo = Tipo::Driver;
    let mut sistema = driver.clone();
    sistema.tipo = Tipo::Sistema;
    assert!(plan::fase(&p.ordenes[2]) < plan::fase(&driver) && plan::fase(&driver) < plan::fase(&sistema));
}

#[test]
fn el_salto_de_rama_exige_confirmarlo() {
    let (inv, f) = filas();
    let mysql = ids(&["winget:Oracle.MySQL"]);
    let p = planificar(&f, &inv, &mysql, &[]);
    assert_eq!((p.ordenes.len(), p.rechazadas[0].1.codigo.as_str()), (0, "salto_sin_confirmar"));
    assert_eq!(planificar(&f, &inv, &mysql, &mysql).ordenes.len(), 1);
}

/// Se puede actualizar lo que solo tiene dudas de versión, si WinGet lo ofrece y el usuario lo confirma.
#[test]
fn la_dudosa_exige_confirmarla() {
    let inv = [programa("studio", "Android Studio", "2026.2", ""), programa("discord", "Discord", "2.0.101652", ""), programa("raro", "Raro", "N-1-gabc", "")];
    let r = con_winget(&inv, vec![candidato("G.Studio", "studio", "2026.2", "2026.2.3.7", true), candidato("D.Discord", "discord", "2.0.101652", "1.0.9274", true), candidato("R.Raro", "raro", "N-1-gabc", "N-2-gdef", false)]);
    let ver = |id: &str| r.filas.iter().find(|f| f.id == id).map(|f| (f.estado, f.marcable, f.marcada));
    assert_eq!(ver("winget:G.Studio"), Some((Estado::Dudoso, true, false)));
    // La numeración del catálogo va por detrás, o WinGet no la ofrece: ni a mano.
    assert_eq!(ver("winget:D.Discord"), Some((Estado::Dudoso, false, false)));
    assert_eq!(ver("winget:R.Raro"), Some((Estado::Dudoso, false, false)));
    let id = ids(&["winget:G.Studio"]);
    assert_eq!(planificar(&r.filas, &inv, &id, &[]).rechazadas[0].1.codigo, "dudosa_sin_confirmar");
    let p = planificar(&r.filas, &inv, &id, &id);
    assert_eq!(p.ordenes.len(), 1);
    // Tras instalarla sigue poniendo «2026.2»: no se afirma ni que sí ni que no.
    assert_eq!(nucleo::actualizar::conseguida(&p.ordenes[0], &Real::Version("2026.2".into())), None);
    assert_eq!(nucleo::actualizar::conseguida(&p.ordenes[0], &Real::Version("2026.2.3.7".into())), Some(true));
}

#[test]
fn no_se_fia_de_lo_que_marque_la_interfaz() {
    let (inv, f) = filas();
    let base = f.iter().find(|x| x.id == "winget:X.Equipo").unwrap();
    let casos: [(&str, fn(&mut Fila)); 7] = [
        ("firmware_no", |f| f.tipo = Tipo::Firmware),
        ("no_instalable", |f| (f.estado, f.marcable) = (Estado::Dudoso, false)),
        ("no_instalable", |f| f.confianza = Confianza::SoloNombre),
        ("no_instalable", |f| f.accion = Accion::AbrirApp(Destino::NvidiaApp)),
        ("no_instalable", |f| f.apartada_por_usuario = Some(Aviso::new("excluida"))),
        ("no_instalable", |f| f.apartada_por_motor = true),
        ("no_instalable", |f| f.marcable = false),
    ];
    for (motivo, cambiar) in casos {
        let mut x = base.clone();
        cambiar(&mut x);
        let p = planificar(&[x], &inv, &ids(&["winget:X.Equipo"]), &ids(&["winget:X.Equipo"]));
        assert_eq!((p.ordenes.len(), p.rechazadas[0].1.codigo.as_str()), (0, motivo));
    }
    assert_eq!(planificar(&f, &inv, &ids(&["winget:No.Existe"]), &[]).rechazadas[0].1.codigo, "ya_no_esta");
    let dos = [base.clone(), Fila { clave_instalado: Some("otra".into()), ..base.clone() }];
    assert_eq!(planificar(&dos, &inv, &ids(&["winget:X.Equipo"]), &[]).rechazadas[0].1.codigo, "instalacion_ambigua");
}

// ---------- Ejecución ----------

type Guion = Box<dyn Fn(&Orden, usize) -> Result<Instalacion, Error> + Send + Sync>;

struct Falso {
    versiones: Mutex<HashMap<String, Real>>,
    descarga: Box<dyn Fn(&Orden, usize, &Cancelacion) -> Result<Vec<Aviso>, Error> + Send + Sync>,
    guion: Guion,
    intentos: Mutex<HashMap<String, usize>>,
    instalando: AtomicUsize,
    bajando: AtomicUsize,
    maximo_bajando: AtomicUsize,
    secuencia: Mutex<Vec<String>>,
}

fn falso(guion: impl Fn(&Orden, usize) -> Result<Instalacion, Error> + Send + Sync + 'static) -> Falso {
    Falso {
        versiones: Default::default(),
        descarga: Box::new(|_, _, _| Ok(vec![])),
        guion: Box::new(guion),
        intentos: Default::default(),
        instalando: AtomicUsize::new(0),
        bajando: AtomicUsize::new(0),
        maximo_bajando: AtomicUsize::new(0),
        secuencia: Default::default(),
    }
}

impl Falso {
    fn intento(&self, clave: String) -> usize {
        let mut i = self.intentos.lock().unwrap();
        let n = i.entry(clave).or_default();
        *n += 1;
        *n
    }
    fn veces(&self, clave: &str) -> usize {
        self.intentos.lock().unwrap().get(clave).copied().unwrap_or(0)
    }
}

impl Instalador for Falso {
    fn descargar(&self, o: &Orden, c: &Cancelacion, _: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        self.maximo_bajando.fetch_max(self.bajando.fetch_add(1, SeqCst) + 1, SeqCst);
        std::thread::sleep(Duration::from_millis(60));
        let r = (self.descarga)(o, self.intento(format!("bajar {}", o.id)), c);
        self.bajando.fetch_sub(1, SeqCst);
        r
    }
    fn instalar(&self, o: &Orden, _: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        assert_eq!(self.instalando.fetch_add(1, SeqCst), 0, "dos instalaciones a la vez");
        std::thread::sleep(Duration::from_millis(3));
        self.secuencia.lock().unwrap().push(o.id.clone());
        let r = (self.guion)(o, self.intento(o.id.clone()));
        if r == Ok(BIEN) {
            self.versiones.lock().unwrap().insert(o.id.clone(), Real::Version(o.hasta.clone().unwrap()));
        }
        self.instalando.fetch_sub(1, SeqCst);
        r
    }
    fn real(&self, o: &Orden) -> Real {
        self.versiones.lock().unwrap().get(&o.id).cloned().unwrap_or(Real::Version(o.desde.clone().unwrap()))
    }
}

fn orden(id: &str) -> Orden {
    Orden {
        id: id.into(),
        proveedor: "p".into(),
        paquete: id.into(),
        nombre: id.into(),
        desde: Some("1.0".into()),
        hasta: Some("1.1".into()),
        clave_instalado: None,
        tipo: Tipo::Programa,
        ambito: Ambito::Equipo,
        instalador: None,
        depende_de: vec![],
    }
}

const BIEN: Instalacion = Instalacion { reinicio: false, avisos: vec![], atencion: None };

fn rapido() -> Ritmo {
    Ritmo { pausa: Duration::from_millis(2), espera_ocupado: Duration::from_millis(60), ..Default::default() }
}

fn lote(ordenes: Vec<Orden>, f: Arc<Falso>) -> Lote {
    Lote { ordenes, instaladores: HashMap::from([("p".to_string(), f as Arc<dyn Instalador>)]), ritmo: rapido(), cancelar: Default::default() }
}

fn correr(nombre: &str, ordenes: Vec<Orden>, f: Falso) -> (Vec<Avance>, Arc<Falso>) {
    let t = Temporal::new(nombre);
    let mut d = Datos::abrir(&t.0).unwrap();
    let f = Arc::new(f);
    let r = lote(ordenes, f.clone()).ejecutar(&mut d, &mut |_| {});
    // Lo que se enseña y lo que queda escrito es lo mismo.
    let h = d.historial(1).unwrap().remove(0);
    assert!(h.fin.is_some());
    assert_eq!(h.pasos.iter().map(|p| p.fin.clone()).collect::<Vec<_>>(), r.iter().map(|a| a.fin.clone()).collect::<Vec<_>>());
    (r, f)
}

fn fin(a: &Avance) -> (Desenlace, &str) {
    let f = a.fin.as_ref().unwrap();
    (f.desenlace, f.motivo.as_ref().map_or("", |m| m.codigo.as_str()))
}

fn error(clase: Clase) -> Error {
    Error::new(clase, Aviso::new("prueba"))
}

#[test]
fn descarga_varias_e_instala_de_una_en_una() {
    let ordenes: Vec<_> = (0..8).map(|n| orden(&format!("x{n}"))).collect();
    let mut f = falso(|_, _| Ok(BIEN));
    // La primera espera a que empiece otra: así no depende de lo rápido que sea el equipo.
    let empezadas = AtomicUsize::new(0);
    f.descarga = Box::new(move |_, _, _| {
        empezadas.fetch_add(1, SeqCst);
        let t = std::time::Instant::now();
        while empezadas.load(SeqCst) < 2 && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(vec![])
    });
    let (r, f) = correr("varias", ordenes, f);
    assert!(r.iter().all(|a| fin(a) == (Desenlace::Hecha, "")));
    assert!((2..=3).contains(&f.maximo_bajando.load(SeqCst)), "{}", f.maximo_bajando.load(SeqCst));
}

#[test]
fn si_no_la_encuentra_porque_ya_se_ha_instalado_no_es_un_fallo() {
    let mut f = falso(|_, _| Ok(BIEN));
    f.descarga = Box::new(|_, _, _| Err(error(Clase::Definitivo)));
    f.versiones.lock().unwrap().insert("puesta".into(), Real::Version("1.1".into()));
    let (r, _) = correr("por_otro_lado", vec![orden("puesta"), orden("no")], f);
    assert_eq!([fin(&r[0]), fin(&r[1])], [(Desenlace::YaEstaba, ""), (Desenlace::Fallida, "prueba")]);
}

#[test]
fn el_sistema_va_al_final_aunque_baje_antes() {
    let mut s = orden("sistema");
    s.tipo = Tipo::Sistema;
    let mut f = falso(|_, _| Ok(BIEN));
    f.descarga = Box::new(|o, _, _| {
        std::thread::sleep(Duration::from_millis(if o.id == "lenta" { 80 } else { 0 }));
        Ok(vec![])
    });
    let (_, f) = correr("orden", vec![s, orden("lenta")], f);
    assert_eq!(*f.secuencia.lock().unwrap(), ["lenta", "sistema"]);
}

#[test]
fn un_fallo_no_para_lo_demas_pero_si_lo_que_depende() {
    let mut hija = orden("hija");
    hija.depende_de = vec!["mala".into()];
    let mut nieta = orden("nieta");
    nieta.depende_de = vec!["hija".into()];
    let (r, f) = correr("dependencias", vec![orden("mala"), hija, nieta, orden("otra")], falso(|o, _| if o.id == "mala" { Err(error(Clase::Definitivo)) } else { Ok(BIEN) }));
    assert_eq!(fin(&r[0]), (Desenlace::Fallida, "prueba"));
    assert_eq!(fin(&r[1]), (Desenlace::Omitida, "dependencia_fallida"));
    assert_eq!(fin(&r[2]), (Desenlace::Omitida, "dependencia_fallida"));
    assert_eq!(fin(&r[3]), (Desenlace::Hecha, ""));
    assert_eq!((f.veces("mala"), f.veces("hija")), (1, 0));
}

#[test]
fn repite_solo_lo_temporal_y_como_mucho_dos_veces() {
    let (r, f) = correr("temporal", vec![orden("a"), orden("b")], falso(|o, n| if o.id == "a" || n < 3 { Err(error(Clase::Temporal)) } else { Ok(BIEN) }));
    assert_eq!(fin(&r[0]), (Desenlace::Fallida, "prueba"));
    assert_eq!(fin(&r[1]), (Desenlace::Hecha, ""));
    assert_eq!((f.veces("a"), f.veces("b")), (3, 3));

    let mut f = falso(|_, _| Ok(BIEN));
    f.descarga = Box::new(|o, n, _| match (o.id.as_str(), n) {
        ("hash", _) => Err(Error::new(Clase::Definitivo, Aviso::new("prueba"))),
        ("red", _) | ("corte", 1) => Err(Error::new(Clase::Temporal, Aviso::new("prueba"))),
        _ => Ok(vec![]),
    });
    let (r, f) = correr("bajadas", vec![orden("hash"), orden("red"), orden("corte")], f);
    assert_eq!([fin(&r[0]).0, fin(&r[1]).0, fin(&r[2]).0], [Desenlace::Fallida, Desenlace::Fallida, Desenlace::Hecha]);
    assert_eq!((f.veces("bajar hash"), f.veces("bajar red"), f.veces("bajar corte")), (1, 3, 2));
    assert_eq!((f.veces("hash"), f.veces("red")), (0, 0), "sin descarga válida no se instala");
}

#[test]
fn espera_a_otro_instalador_con_limite() {
    let (r, f) = correr("ocupado", vec![orden("a"), orden("b")], falso(|o, n| if o.id == "a" || n < 6 { Err(error(Clase::Ocupado)) } else { Ok(BIEN) }));
    assert_eq!(fin(&r[0]), (Desenlace::Omitida, "prueba"));
    assert_eq!(fin(&r[1]), (Desenlace::Hecha, ""));
    assert!(f.veces("a") > 3);
}

#[test]
fn no_se_cree_el_codigo_de_salida() {
    // Dice que bien y no cambia nada.
    struct Mentiroso(Real, Result<Instalacion, Error>, AtomicUsize);
    impl Instalador for Mentiroso {
        fn descargar(&self, _: &Orden, _: &Cancelacion, _: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
            Ok(vec![])
        }
        fn instalar(&self, _: &Orden, _: &dyn Fn(u8)) -> Result<Instalacion, Error> {
            self.2.fetch_add(1, SeqCst);
            self.1.clone()
        }
        fn real(&self, _: &Orden) -> Real {
            if self.2.load(SeqCst) == 0 { Real::Version("1.0".into()) } else { self.0.clone() }
        }
    }
    let v = |x: &str| Real::Version(x.into());
    use Desenlace::*;
    for (n, (despues, dijo, esperado, motivo)) in [
        (v("1.0"), Ok(BIEN), Fallida, "no_ha_cambiado"),
        (Real::Desconocido, Ok(BIEN), Incierta, "sin_confirmar"),
        (v("1.1"), Err(error(Clase::Definitivo)), Hecha, "error_pero_instalada"),
        (v("1.1"), Err(error(Clase::Incierto)), Hecha, "error_pero_instalada"),
        (v("1.0"), Err(error(Clase::Incierto)), Incierta, "prueba"),
        (Real::Desconocido, Err(error(Clase::Temporal)), Incierta, "sin_confirmar"),
        (v("1.1"), Err(error(Clase::Temporal)), Hecha, ""),
        (v("1.0"), Err(error(Clase::Atencion)), RequiereAtencion, "prueba"),
        (v("1.0"), Ok(Instalacion { reinicio: true, ..BIEN }), PendienteDeReiniciar, ""),
        (v("1.2"), Ok(BIEN), Hecha, ""),
    ]
    .into_iter()
    .enumerate()
    {
        let t = Temporal::new(&format!("mentiroso{n}"));
        let m = Arc::new(Mentiroso(despues, dijo, AtomicUsize::new(0)));
        let l = Lote { ordenes: vec![orden("a")], instaladores: HashMap::from([("p".into(), m.clone() as Arc<dyn Instalador>)]), ritmo: rapido(), cancelar: Default::default() };
        let r = l.ejecutar(&mut Datos::abrir(&t.0).unwrap(), &mut |_| {});
        assert_eq!(fin(&r[0]), (esperado, motivo), "caso {n}");
        assert_eq!(m.2.load(SeqCst), 1, "caso {n}: no se repite");
    }
}

#[test]
fn no_toca_lo_que_se_actualizo_solo() {
    let f = falso(|_, _| Ok(BIEN));
    f.versiones.lock().unwrap().insert("a".into(), Real::Version("1.1".into()));
    let (r, f) = correr("solo", vec![orden("a")], f);
    assert_eq!(fin(&r[0]), (Desenlace::YaEstaba, ""));
    assert_eq!(f.veces("a"), 0);
}

#[test]
fn cancelar_deja_acabar_la_actual() {
    let t = Temporal::new("cancelar-lote");
    let c = Cancelacion::default();
    let c2 = c.clone();
    let f = Arc::new(falso(move |_, _| {
        c2.cancelar();
        std::thread::sleep(Duration::from_millis(80));
        Ok(BIEN)
    }));
    let mut l = lote(vec![orden("a"), orden("b"), orden("c")], f.clone());
    l.cancelar = c;
    let r = l.ejecutar(&mut Datos::abrir(&t.0).unwrap(), &mut |_| {});
    assert_eq!(r.iter().map(|a| fin(a).0).collect::<Vec<_>>(), [Desenlace::Hecha, Desenlace::Cancelada, Desenlace::Cancelada]);
    assert_eq!(f.secuencia.lock().unwrap().len(), 1);
}

#[test]
fn cancelar_una_descarga_no_habla_de_la_busqueda() {
    let mut f = falso(|_, _| Ok(BIEN));
    f.descarga = Box::new(|_, _, _| Err(Error::new(Clase::Cancelado, Aviso::new("cancelado"))));
    let (r, _) = correr("cancelar-descarga", vec![orden("a")], f);
    assert_eq!(fin(&r[0]), (Desenlace::Cancelada, "instalacion_cancelada"));
}

#[test]
fn lo_que_ya_estaba_no_lleva_avisos_del_instalador() {
    let mut f = falso(|_, _| Ok(BIEN));
    f.versiones.get_mut().unwrap().insert("a".into(), Real::Version("1.1".into()));
    f.descarga = Box::new(|_, _, _| Ok(vec![Aviso::new("sin_firma")]));
    let (r, _) = correr("ya-estaba-sin-firma", vec![orden("a")], f);
    let x = r[0].fin.as_ref().unwrap();
    assert_eq!((x.desenlace, x.avisos.len()), (Desenlace::YaEstaba, 0));
}

#[test]
fn un_error_de_programacion_no_bloquea_el_lote() {
    let (r, _) = correr("panico", vec![orden("a"), orden("b")], falso(|o, _| if o.id == "a" { panic!("a propósito") } else { Ok(BIEN) }));
    assert_eq!(fin(&r[0]), (Desenlace::Incierta, "fallo_interno"));
}

#[test]
fn sin_diario_no_se_instala() {
    let t = Temporal::new("sin-diario");
    let mut d = Datos::abrir(&t.0).unwrap();
    rusqlite::Connection::open(t.0.join("datos.db")).unwrap().execute_batch("DROP TABLE pasos").unwrap();
    let f = Arc::new(falso(|_, _| Ok(BIEN)));
    let r = lote(vec![orden("a")], f.clone()).ejecutar(&mut d, &mut |_| {});
    assert_eq!(fin(&r[0]), (Desenlace::Omitida, "diario_no_escribe"));
    assert_eq!(f.veces("a"), 0);
}

// ---------- Diario ----------

#[test]
fn recupera_un_corte_mirando_el_equipo() {
    let t = Temporal::new("corte");
    let mut d = Datos::abrir(&t.0).unwrap();
    let nombres = ["acabada", "a_medias_bien", "a_medias_mal", "a_medias_nose", "bajando", "en_cola", "sola"];
    let l = d.abrir_lote(&nombres.map(orden)).unwrap();
    d.anotar_fin(l, 0, &Fin::new(Desenlace::Hecha)).unwrap();
    (1..4).for_each(|n| d.anotar_paso(l, n, Paso::Instalando).unwrap());
    d.anotar_paso(l, 4, Paso::Descargando).unwrap();
    // El programa muere aquí y se vuelve a abrir.
    drop(d);
    let d = Datos::abrir(&t.0).unwrap();
    assert!(d.lote_interrumpido().unwrap().is_some());
    let quedan = d
        .recuperar(&|o| match o.id.as_str() {
            "a_medias_bien" | "sola" => Real::Version("1.1".into()),
            "a_medias_nose" => Real::Desconocido,
            _ => Real::Version("1.0".into()),
        })
        .unwrap();
    assert_eq!(quedan.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["a_medias_mal", "bajando", "en_cola"]);
    let h = d.historial(5).unwrap();
    use Desenlace::*;
    assert_eq!(h[0].pasos.iter().map(|p| p.fin.as_ref().unwrap().desenlace).collect::<Vec<_>>(), [Hecha, Hecha, Cancelada, Incierta, Cancelada, Cancelada, YaEstaba]);
    assert!(d.lote_interrumpido().unwrap().is_none());
    assert!(d.recuperar(&|_| unreachable!()).unwrap().is_empty());
}

#[test]
fn confirma_tras_reiniciar_y_no_antes() {
    let t = Temporal::new("reinicio");
    let mut d = Datos::abrir(&t.0).unwrap();
    let l = d.abrir_lote(&["bien", "mal"].map(orden)).unwrap();
    for n in 0..2 {
        d.anotar_fin(l, n, &Fin::new(Desenlace::PendienteDeReiniciar)).unwrap();
    }
    d.cerrar_lote(l).unwrap();
    let real = |o: &Orden| Real::Version(if o.id == "bien" { "1.1" } else { "1.0" }.into());
    let ahora = nucleo::util::ahora();
    assert_eq!(d.revisar_reinicios(ahora - 100, &real).unwrap(), 0);
    assert_eq!(d.revisar_reinicios(ahora + 100, &real).unwrap(), 2);
    let h = d.historial(1).unwrap().remove(0);
    assert_eq!(h.pasos[0].fin.as_ref().unwrap().desenlace, Desenlace::Hecha);
    assert_eq!(h.pasos[1].fin.as_ref().unwrap().motivo.as_ref().unwrap().codigo, "no_quedo_tras_reiniciar");
}

#[test]
fn una_base_antigua_se_amplia_sin_perder_nada() {
    let t = Temporal::new("migracion");
    {
        let d = Datos::abrir(&t.0).unwrap();
        d.guardar_ajustes(&nucleo::politicas::Ajustes { espera_dias: 7, ..Default::default() }).unwrap();
    }
    rusqlite::Connection::open(t.0.join("datos.db")).unwrap().execute_batch("DROP TABLE pasos; DROP TABLE lotes; PRAGMA user_version=1").unwrap();
    let mut d = Datos::abrir(&t.0).unwrap();
    assert_eq!(d.ajustes().espera_dias, 7);
    assert!(d.abrir_lote(&[orden("a")]).is_ok());
}

#[test]
fn todo_desenlace_tiene_texto() {
    use Desenlace::*;
    for x in [Hecha, YaEstaba, PendienteDeReiniciar, Fallida, Omitida, RequiereAtencion, Cancelada, Incierta] {
        assert!(!nucleo::textos::de_codigo("desenlace", &x).starts_with("desenlace."), "{x:?}");
    }
}
