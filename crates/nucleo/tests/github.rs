//! Programas unidos a mano con un proyecto de GitHub. Las respuestas son de mentira.

mod comun;
use comun::*;
use nucleo::modelo::*;
use nucleo::politicas::Enlace;
use nucleo::proveedores::github::{interpretar, proyecto, Github};
use nucleo::proveedores::{Cancelacion, Fallo};

fn publicada(etiqueta: &str, prueba: bool) -> Vec<u8> {
    serde_json::json!({ "tag_name": etiqueta, "draft": false, "prerelease": prueba, "html_url": format!("https://github.com/cavrn/encore/releases/tag/{etiqueta}"), "published_at": "2026-12-01T10:00:00Z" }).to_string().into_bytes()
}

#[test]
fn entiende_el_enlace_del_proyecto() {
    for t in ["https://github.com/cavrn/encore", "github.com/cavrn/encore/releases", " cavrn/encore/ ", "https://www.github.com/cavrn/encore.git"] {
        assert_eq!(proyecto(t).as_deref(), Some("cavrn/encore"), "{t}");
    }
    for t in ["", "cavrn", "https://github.com/", "cavrn/en core", "../x/y", "cavrn/encore\"&calc"] {
        assert_eq!(proyecto(t), None, "{t}");
    }
}

#[test]
fn lee_la_ultima_version_publicada() {
    let v = interpretar(&publicada("v2.8.0", false)).unwrap();
    assert_eq!((v.version.as_str(), v.enlace.as_deref()), ("2.8.0", Some("https://github.com/cavrn/encore/releases/tag/v2.8.0")));
    assert!(v.fecha.is_some());
    assert_eq!(interpretar(&publicada("release-1.4", false)).unwrap().version, "1.4");
    assert!(interpretar(&publicada("v3.0.0-beta", true)).is_none(), "las de prueba no cuentan");
    assert!(interpretar(&publicada("latest", false)).is_none(), "sin número no hay versión");
    assert!(interpretar(b"{}").is_none());
}

#[test]
fn solo_avisa_y_uno_que_falla_no_estropea_los_demas() {
    let encore = programa("{e}", "RTX Encore Hub", "2.7.0", "cavrn");
    let otro = programa("{o}", "Otro", "1.0", "x");
    let enlace = |i: &Instalado, p: &str| Enlace { clave: i.clave.clone(), nombre: i.nombre.clone(), winget: String::new(), github: p.into() };
    let g = Github { enlaces: vec![enlace(&encore, "cavrn/encore"), enlace(&otro, "x/otro")], copias: Default::default() };
    let r = g
        .consultar_con(&[encore.clone(), otro], &Cancelacion::default(), &|p| if p == "cavrn/encore" { Ok(publicada("v2.8.0", false)) } else { Err(Aviso::new("sin_red")) })
        .unwrap();
    let c = &r.candidatos[0];
    assert_eq!((r.candidatos.len(), c.version_instalada.as_deref(), c.version_disponible.as_deref()), (1, Some("2.7.0"), Some("2.8.0")));
    assert_eq!((c.accion, c.clave_instalado.as_deref()), (Accion::Ninguna, Some(encore.clave.as_str())));
    assert!(c.detalle.novedades_url.as_deref().is_some_and(|u| u.starts_with("https://github.com/cavrn/encore")));
    assert_eq!(r.avisos[0].codigo, "enlaces_sin_comprobar");

    let ya = g.consultar_con(&[encore.clone()], &Cancelacion::default(), &|_| Ok(publicada("v2.7.0", false))).unwrap();
    assert!(!ya.candidatos[0].ofrecida, "con la misma versión está al día, no es dudosa");

    let nada = Github { enlaces: vec![], copias: Default::default() };
    assert!(matches!(nada.consultar_con(&[encore], &Cancelacion::default(), &|_| unreachable!()), Err(Fallo::NoAplica)));
}

#[test]
fn con_instalador_claro_se_puede_actualizar() {
    let encore = programa("{e}", "RTX Encore Hub", "2.7.0", "cavrn");
    let g = Github { enlaces: vec![Enlace { clave: encore.clave.clone(), nombre: encore.nombre.clone(), winget: String::new(), github: "cavrn/encore".into() }], copias: Default::default() };
    let archivo = |nombre: &str, huella: bool| {
        let mut a = serde_json::json!({ "name": nombre, "size": 5000, "browser_download_url": format!("https://github.com/cavrn/encore/releases/download/v2.8.0/{nombre}") });
        if huella {
            a["digest"] = format!("sha256:{}", "b".repeat(64)).into();
        }
        a
    };
    let con = |assets: Vec<serde_json::Value>| {
        let mut j: serde_json::Value = serde_json::from_slice(&publicada("v2.8.0", false)).unwrap();
        j["assets"] = assets.into();
        let r = g.consultar_con(&[encore.clone()], &Cancelacion::default(), &|_| Ok(j.to_string().into_bytes())).unwrap();
        r.candidatos.into_iter().next().unwrap()
    };

    let c = con(vec![archivo("Encore-2.8.0-x64-setup.exe", true), archivo("Encore-2.8.0-arm64-setup.exe", true), archivo("Encore-2.8.0.zip", true)]);
    assert_eq!((c.accion, c.categoria, c.detalle.metodo.as_deref(), c.detalle.tamano), (Accion::Actualizar, Categoria::Recomendada, Some("github_exe"), Some(5000)));
    assert_eq!(c.avisos[0].codigo, "github_instalable");

    // Sin huella no se puede comprobar: solo avisa y dice por qué.
    let c = con(vec![archivo("Encore-2.8.0-x64-setup.exe", false)]);
    assert_eq!((c.accion, c.avisos[0].codigo.as_str()), (Accion::Ninguna, "github_sin_huella"));
    let c = con(vec![archivo("Encore-A.exe", true), archivo("Encore-B.exe", true)]);
    assert_eq!((c.accion, c.avisos[0].codigo.as_str()), (Accion::Ninguna, "github_varios_instaladores"));
}

#[test]
fn reconoce_lo_instalado_con_msi() {
    use nucleo::proveedores::github::es_msi;
    assert!(es_msi("hklm64:{00000409-78e1-11d2-b60f-006097c998e7}"));
    assert!(!es_msi("hklm64:steam app 730"));
    assert!(!es_msi("hkcu:{e}"));
}
