mod comun;
use comun::*;
use nucleo::modelo::*;
use nucleo::politicas::*;

const AHORA: i64 = 1_800_000_000;
const DIA: i64 = 86_400;

fn base() -> Resultado {
    con_winget(
        &[programa("a", "App", "1.0", "Alguien"), programa("b", "Otra 8.0", "8.0.1", "Alguien")],
        vec![candidato("X.App", "a", "1.0", "1.1", true), candidato("X.Otra", "b", "8.0.1", "8.4.0", true)],
    )
}

fn con(p: Politica, a: Ajustes) -> Resultado {
    let mut r = base();
    aplicar(&mut r, &Politicas::from([("winget:X.App".to_string(), p)]), &a, AHORA);
    r
}

fn fila<'a>(r: &'a Resultado, id: &str) -> Option<&'a Fila> {
    r.filas.iter().find(|f| f.id == id)
}

#[test]
fn marca_solo_lo_seguro() {
    let r = base();
    assert!(fila(&r, "winget:X.App").unwrap().marcada);
    assert!(!fila(&r, "winget:X.Otra").unwrap().marcada);
}

/// Cada motivo por separado basta para no marcar.
#[test]
fn nunca_marca_drivers_firmware_betas_ni_dudosos() {
    let sin_marcar = |cambiar: &dyn Fn(&mut Candidato)| {
        let mut c = candidato("X.App", "a", "1.0", "1.1", true);
        cambiar(&mut c);
        con_winget(&[programa("a", "App", "1.0", "")], vec![c]).filas.iter().all(|f| !f.marcada)
    };
    assert!(!sin_marcar(&|_| {}));
    assert!(sin_marcar(&|c| c.tipo = Tipo::Driver));
    assert!(sin_marcar(&|c| c.tipo = Tipo::Firmware));
    assert!(sin_marcar(&|c| c.version_disponible = Some("1.1-beta".into())));
    assert!(sin_marcar(&|c| c.version_disponible = Some("2.0".into())));
    assert!(sin_marcar(&|c| c.version_disponible = Some("???".into())));
    assert!(sin_marcar(&|c| c.ancla = Some(Ancla::Suave)));
    assert!(sin_marcar(&|c| c.avisos.push(Aviso::new("pins_no_leidos"))));
    assert!(sin_marcar(&|c| c.categoria = Categoria::Opcional));
    assert!(sin_marcar(&|c| c.detalle.compatible = Some(false)));
    assert!(sin_marcar(&|c| c.accion = Accion::AbrirApp(Destino::NvidiaApp)));
}

#[test]
fn una_union_por_nombre_nunca_se_marca() {
    let mut c = candidato("X.App", "", "1.0", "1.1", true);
    c.nombre = "App".into();
    let r = con_winget(&[programa("a", "App", "1.0", "Alguien")], vec![c.clone()]);
    assert_eq!((r.filas[0].estado, r.filas[0].confianza, r.filas[0].marcable), (Estado::Dudoso, Confianza::SoloNombre, false));
    c.fabricante = Some("Alguien, Inc.".into());
    let r = con_winget(&[programa("a", "App", "1.0", "Alguien")], vec![c]);
    assert_eq!((r.filas[0].estado, r.filas[0].confianza), (Estado::Actualizacion, Confianza::NombreYFabricante));
}

#[test]
fn excluir_posponer_y_volver() {
    let r = con(Politica { excluida: true, ..Default::default() }, Ajustes::default());
    assert!(fila(&r, "winget:X.App").is_none());
    assert_eq!(motivo(&r.apartadas[0]), "excluida");
    let r = con(Politica { pospuesta_hasta: Some(AHORA + DIA), ..Default::default() }, Ajustes::default());
    assert_eq!(motivo(&r.apartadas[0]), "pospuesta");
    let mut r = con(Politica { pospuesta_hasta: Some(AHORA - 1), ..Default::default() }, Ajustes::default());
    assert!(fila(&r, "winget:X.App").unwrap().marcada);
    // Quitar la política la devuelve a la lista sin buscar otra vez.
    let excluir = Politicas::from([("winget:X.App".into(), Politica { excluida: true, ..Default::default() })]);
    aplicar(&mut r, &excluir, &Ajustes::default(), AHORA);
    assert_eq!(r.apartadas.len(), 1);
    aplicar(&mut r, &Politicas::new(), &Ajustes::default(), AHORA);
    let f = fila(&r, "winget:X.App").unwrap();
    assert!(f.marcada && f.motivo.is_none() && r.apartadas.is_empty());
}

/// Excluir algo dudoso y volver a incluirlo no puede borrar por qué era dudoso.
#[test]
fn volver_conserva_el_motivo_original() {
    let mut r = con_winget(&[programa("a", "App", "4.0", "")], vec![candidato("X.App", "a", "4.0", "2.6", false)]);
    assert_eq!(motivo(&r.filas[0]), "no_comparable");
    let excluir = Politicas::from([("winget:X.App".into(), Politica { excluida: true, ..Default::default() })]);
    aplicar(&mut r, &excluir, &Ajustes::default(), AHORA);
    assert_eq!(motivo(&r.apartadas[0]), "excluida");
    aplicar(&mut r, &Politicas::new(), &Ajustes::default(), AHORA);
    assert_eq!((r.filas[0].estado, motivo(&r.filas[0])), (Estado::Dudoso, "no_comparable"));
}

#[test]
fn lo_que_aparta_el_motor_no_vuelve_solo() {
    let mut c = candidato("X.App", "a", "1.0", "1.1", true);
    c.ancla = Some(Ancla::Bloqueada);
    let mut r = con_winget(&[programa("a", "App", "1.0", "")], vec![c]);
    aplicar(&mut r, &Politicas::new(), &Ajustes::default(), AHORA);
    assert_eq!((r.filas.len(), motivo(&r.apartadas[0])), (0, "pin_bloqueada"));
}

#[test]
fn fijar_version() {
    let fijar = |v: &str| con(Politica { fijada: Some(v.into()), ..Default::default() }, Ajustes::default());
    assert!(fila(&fijar("1"), "winget:X.App").is_some());
    assert_eq!(motivo(&fijar("1.0").apartadas[0]), "fijada");
}

#[test]
fn canal_beta_solo_si_se_elige() {
    let mut r = con_winget(&[programa("a", "App", "1.0", "")], vec![candidato("X.App", "a", "1.0", "1.1-beta.2", true)]);
    assert_eq!(motivo(&r.apartadas[0]), "beta_no_elegida");
    let beta = Politicas::from([("winget:X.App".into(), Politica { acepta_beta: true, ..Default::default() })]);
    aplicar(&mut r, &beta, &Ajustes::default(), AHORA);
    assert_eq!((r.filas[0].categoria, r.filas[0].marcada), (Categoria::Beta, false));
}

#[test]
fn periodo_de_espera() {
    let marcada = |categoria, fecha: Option<i64>| {
        let mut c = candidato("X.App", "a", "1.0", "1.1", true);
        (c.categoria, c.detalle.fecha) = (categoria, fecha);
        let mut r = con_winget(&[programa("a", "App", "1.0", "")], vec![c]);
        aplicar(&mut r, &Politicas::new(), &Ajustes { espera_dias: 7, ..Default::default() }, AHORA);
        r.filas[0].marcada
    };
    assert!(!marcada(Categoria::Recomendada, Some(AHORA - 2 * DIA)));
    assert!(marcada(Categoria::Recomendada, Some(AHORA - 8 * DIA)));
    assert!(!marcada(Categoria::Recomendada, None));
    // Las de seguridad no esperan.
    assert!(marcada(Categoria::SeguridadCritica, Some(AHORA)));
}

#[test]
fn marcar_de_golpe() {
    let mut f = base().filas;
    f.push(Fila { id: "fw".into(), tipo: Tipo::Firmware, categoria: Categoria::Firmware, marcable: false, ..f[0].clone() });
    f.push(Fila { id: "drv".into(), tipo: Tipo::Driver, riesgo: Riesgo::Medio, ..f[0].clone() });
    let marcadas = |f: &[Fila]| f.iter().filter(|f| f.marcada).map(|f| f.id.clone()).collect::<Vec<_>>();
    seleccionar(&mut f, Seleccion::Todo);
    assert_eq!(marcadas(&f), ["winget:X.App", "drv"]);
    seleccionar(&mut f, Seleccion::Recomendadas);
    assert_eq!(marcadas(&f), ["winget:X.App"]);
    seleccionar(&mut f, Seleccion::Nada);
    assert!(marcadas(&f).is_empty());
    seleccionar(&mut f, Seleccion::Categoria(Categoria::Recomendada));
    assert_eq!(marcadas(&f), ["winget:X.App", "drv"]);
}
