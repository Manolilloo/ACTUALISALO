//! Respuestas reales, inventadas y rotas de cada proveedor. Ninguna prueba sale a la red.

mod comun;
use comun::*;
use nucleo::modelo::*;
use nucleo::politicas::TipoNvidia;
use nucleo::proveedores::{nvidia::*, store, winget::*, *};

// ---------- Store ----------

#[test]
fn store_solo_acepta_lo_conocido() {
    use store::{interpretar, Lectura::*};
    let sin_novedades = || Completa(vec![], vec![]);
    let vacia = r#"{"schemaVersion":1,"command":"updates","type":"completed","data":{"status":"succeeded","count":0,"partial":false}}"#;
    assert_eq!(interpretar(vacia), sin_novedades());
    assert_eq!(interpretar(&format!("\u{feff}{vacia}\r\n\r\n")), sin_novedades());
    // Respuesta real con novedades, recortada a tres.
    let real = include_str!("datos/store-novedades.jsonl");
    let Completa(v, ajenas) = interpretar(real) else { panic!() };
    assert_eq!((v.len(), ajenas.len()), (3, 0));
    // Respuesta real del 23-12-2026: PowerToys tiene su propio instalador y no estropea las demás.
    let con_ajena = include_str!("datos/store-ajenas.jsonl");
    let Completa(w, ajenas) = interpretar(con_ajena) else { panic!() };
    assert_eq!((w.iter().map(|n| n.nombre.as_str()).collect::<Vec<_>>(), ajenas), (vec!["Terminal Windows", "WhatsApp", "XBOX"], vec!["Microsoft PowerToys".to_string()]));
    assert_eq!((v[1].familia.as_str(), v[1].nombre.as_str(), v[1].version.as_deref()), ("Microsoft.WindowsCamera_8wekyb3d8bbwe", "Cámara de Windows", Some("2023.2312.3.0")));
    for rota in [
        vacia.replace(":0,", ":3,"),
        real.replace("\"count\":3", "\"count\":2"),
        real.replacen("StoreUpdateAvailable", "OtraCosa", 1),
        real.replacen("Microsoft.WindowsCamera_8wekyb3d8bbwe", "--apply", 1),
        real.lines().rev().collect::<Vec<_>>().join("\n"),
        con_ajena.replace("XP89DCGQ3K6VLD", "--apply"),
        con_ajena.replace("\"count\":4", "\"count\":3"),
        String::new(),
        "No hay actualizaciones".into(),
        vacia.replace("succeeded", "failed"),
        vacia.replace("false", "true"),
        vacia.replace("\"schemaVersion\":1", "\"schemaVersion\":2"),
        vacia.replace("\"count\":0,", ""),
        vacia.replace("updates", "installed"),
        format!("{vacia}\n{vacia}"),
        format!("{vacia}\n{{\"cortado"),
    ] {
        assert_eq!(interpretar(&rota), NoReconocida, "{rota}");
    }
}

#[test]
fn store_nunca_aplica() {
    assert_eq!(store::ARGUMENTOS, ["updates", "--format", "jsonl"]);
}

#[test]
fn familias_de_paquete() {
    for buena in ["Microsoft.WindowsCamera_8wekyb3d8bbwe", "MicrosoftWindows.CrossDevice_cw5n1h2txyewy", "A-b.C_0123456789abc"] {
        assert!(store::familia_valida(buena), "{buena}");
    }
    for mala in ["", "--apply_8wekyb3d8bbwe", "Microsoft.X", "Microsoft.X_corto", "Con espacio_8wekyb3d8bbwe", "A.B_8wekyb3d8bbw\"", "Visual Studio Code"] {
        assert!(!store::familia_valida(mala), "{mala}");
    }
}

#[test]
fn store_ausente_o_ajena() {
    let t = Temporal::new("store");
    let consultar = |exe: std::path::PathBuf| store::Store::con_ejecutable(exe, t.0.clone()).consultar(&[], &Cancelacion::default());
    assert_eq!(consultar(t.0.join("no-existe.exe")).unwrap_err(), Fallo::Error(Aviso::new("store_ausente")));
    // Un programa que no es la herramienta de la Store.
    let ajeno = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\hostname.exe");
    assert!(matches!(consultar(ajeno).unwrap_err(), Fallo::Error(_)));
}

// ---------- WinGet ----------

#[test]
fn winget_sin_app_installer() {
    // Error real de COM con clases que no existen: lo mismo que ve un equipo sin App Installer.
    let e = Winget::sin_app_installer().consultar(&[], &Cancelacion::default()).unwrap_err();
    assert_eq!(e, Fallo::Error(Aviso::new("winget_ausente")));
}

#[test]
fn winget_danado_se_explica() {
    let explicar = |c: u32| nucleo::proveedores::winget::explicar(&windows_core::Error::from(windows_core::HRESULT(c as i32))).codigo;
    assert_eq!(explicar(0x8008_0005), "winget_danado");
    assert_eq!(explicar(0x8007_3D54), "winget_sin_winmd");
    assert_eq!(explicar(0x8000_4005), "winget_error");
}

#[test]
fn respeta_los_pin_del_usuario() {
    let t = Temporal::new("pin");
    let ruta = t.0.join("pinning.db");
    assert_eq!(leer_pins(&ruta).unwrap(), []);
    // Esquema 1.0 publicado en el código de WinGet.
    let c = rusqlite::Connection::open(&ruta).unwrap();
    c.execute_batch(
        "CREATE TABLE pin(package_id TEXT NOT NULL, source_id TEXT NOT NULL, type INT64 NOT NULL, version TEXT NOT NULL);
         INSERT INTO pin VALUES('X.Suave','s',2,''),('x.bloqueada','s',4,''),('X.Rango','s',3,'1.1.*'),('{cod}','local',4,'');",
    )
    .unwrap();
    drop(c);
    let pins = leer_pins(&ruta).unwrap();
    let nombres = ["X.Suave", "X.Bloqueada", "X.Rango", "X.Codigo", "X.Libre"];
    let codigos = ["a", "b", "c", "{cod}", "e"];
    let mut cands: Vec<_> = nombres.iter().zip(codigos).map(|(n, c)| candidato(n, c, "1.0", "1.2", true)).collect();
    aplicar_pins(&mut cands, &pins);
    let inv: Vec<_> = codigos.iter().map(|c| programa(c, c, "1.0", "")).collect();
    let r = con_winget(&inv, cands.clone());
    let filas: Vec<_> = r.filas.iter().map(|f| (f.id.as_str(), f.marcada)).collect();
    assert_eq!(filas, [("winget:X.Suave", false), ("winget:X.Libre", true)]);
    let mut motivos: Vec<_> = r.apartadas.iter().map(motivo).collect();
    motivos.sort();
    assert_eq!(motivos, ["pin_bloqueada", "pin_bloqueada", "pin_rango"]);
    // Dentro del rango sí se propone.
    cands[2].version_disponible = Some("1.1.9".into());
    assert!(con_winget(&inv, cands).filas.iter().any(|f| f.id == "winget:X.Rango" && f.marcada));
}

#[test]
fn base_de_pins_irreconocible_da_error() {
    let t = Temporal::new("pin-roto");
    let ruta = t.0.join("pinning.db");
    std::fs::write(&ruta, "esto no es una base de datos, es texto suficientemente largo").unwrap();
    assert!(leer_pins(&ruta).is_err());
}

// ---------- NVIDIA ----------

const MODELOS: &str = r#"<?xml version="1.0"?><LookupValueSearch><LookupValues>
<LookupValue ParentID="107"><Name>GeForce RTX 2080</Name><Value>879</Value></LookupValue>
<LookupValue ParentID="111"><Name>GeForce RTX 2080</Name><Value>890</Value></LookupValue>
<LookupValue ParentID="127"><Name>NVIDIA GeForce RTX 4080 SUPER</Name><Value>1041</Value></LookupValue>
<LookupValue ParentID="127"><Name>NVIDIA GeForce RTX 4080</Name><Value>999</Value></LookupValue>
</LookupValues></LookupValueSearch>"#;

fn respuesta(version: &str, beta: &str) -> String {
    format!(
        r#"{{"Success":"5","IDS":[{{"downloadInfo":{{"Version":"{version}","IsBeta":"{beta}","ReleaseDateTime":"Tue Dec 01, 2026","DownloadURLFileSize":"1.04 GB","DetailsURL":"https://www.nvidia.com/en-us/drivers/details/288950/"}}}}]}}"#
    )
}

fn grafica(nombre: &str, version: &str) -> Instalado {
    Instalado {
        clave: format!("driver:{}\\0001", nucleo::inventario::drivers::PANTALLA),
        origen: Origen::Driver,
        codigo: None,
        familia: Some("pci\\ven_10de&dev_2704".into()),
        ..programa("x", nombre, version, "NVIDIA")
    }
}

fn consultar_nvidia(nombre: &str, instalada: &str, servicio: &dyn Fn(&str) -> Result<String, Aviso>) -> Result<Respuesta, Fallo> {
    Nvidia { preferencia: TipoNvidia::GameReady }.consultar_con(&[grafica(nombre, instalada)], &Cancelacion::default(), &|_, ruta| {
        if ruta.contains("lookupValueSearch") {
            Ok(MODELOS.into())
        } else {
            servicio(ruta).map(String::into_bytes)
        }
    })
}

#[test]
fn nvidia_ofrece_abrir_la_app() {
    let r = consultar_nvidia("NVIDIA GeForce RTX 4080", "32.0.16.1088", &|_| Ok(respuesta("621.47", "0"))).unwrap();
    let inv = [grafica("NVIDIA GeForce RTX 4080", "32.0.16.1088")];
    let r = resultado(&inv, &[parcial("nvidia", bien(), Some(r), &[&inv[0]])]);
    let f = &r.filas[0];
    assert_eq!((f.instalada.as_deref(), f.disponible.as_deref()), (Some("610.88"), Some("621.47")));
    assert_eq!((f.accion, f.marcada, f.marcable), (Accion::AbrirApp(Destino::NvidiaApp), false, false));
    assert_eq!((f.detalle.tamano.map(|t| t >> 20), f.detalle.fecha), (Some(1064), Some(1_796_083_200)));
    // Al día: sin fila y driver comprobado.
    let al_dia = consultar_nvidia("NVIDIA GeForce RTX 4080", "32.0.16.2147", &|_| Ok(respuesta("621.47", "0"))).unwrap();
    let r = resultado(&inv, &[parcial("nvidia", bien(), Some(al_dia), &[&inv[0]])]);
    assert_eq!((r.filas.len(), r.cobertura.drivers_comprobados), (0, 1));
}

#[test]
fn nvidia_ante_cualquier_rareza_no_comprueba() {
    let con = |s: &str| {
        let s = s.to_string();
        consultar_nvidia("NVIDIA GeForce RTX 4080", "32.0.16.1088", &move |_| Ok(s.clone()))
    };
    let rotas = ["", "<html>mantenimiento</html>", "{}", r#"{"Success":"0","IDS":[]}"#, &respuesta("621", "0"), &respuesta("nueva", "0"), &respuesta("621.47", "1")];
    for rota in rotas {
        assert_eq!(con(rota).unwrap_err(), Fallo::Error(Aviso::new("nvidia_no_reconocida")), "{rota}");
    }
    let sin_red = consultar_nvidia("NVIDIA GeForce RTX 4080", "32.0.16.1088", &|_| Err(Aviso::new("sin_red"))).unwrap_err();
    assert_eq!(sin_red, Fallo::Error(Aviso::new("sin_red")));
    let rara = consultar_nvidia("NVIDIA Rara", "32.0.16.1088", &|_| Ok(respuesta("621.47", "0"))).unwrap_err();
    assert!(matches!(rara, Fallo::Error(a) if a.codigo == "nvidia_modelo"));
    let sin_grafica = Nvidia { preferencia: TipoNvidia::Studio }.consultar_con(&[], &Cancelacion::default(), &|_, _| unreachable!());
    assert_eq!(sin_grafica.unwrap_err(), Fallo::NoAplica);
}

#[test]
fn nvidia_con_modelo_repetido() {
    assert_eq!(buscar_modelo(MODELOS, "NVIDIA GeForce RTX 2080"), [879, 890]);
    assert_eq!(buscar_modelo(MODELOS, "NVIDIA GeForce RTX 4080"), [999]);
    assert!(consultar_nvidia("NVIDIA GeForce RTX 2080", "32.0.16.1088", &|_| Ok(respuesta("621.47", "0"))).is_ok());
    let distintas = consultar_nvidia("NVIDIA GeForce RTX 2080", "32.0.16.1088", &|r| {
        Ok(respuesta(if r.contains("pfid=879") { "621.47" } else { "600.10" }, "0"))
    });
    assert_eq!(distintas.unwrap_err(), Fallo::Error(Aviso::new("nvidia_ambigua")));
}

#[test]
fn nvidia_solo_envia_lo_imprescindible() {
    let ruta = Nvidia { preferencia: TipoNvidia::Studio }.ruta(999);
    let datos: Vec<_> = ruta.split_once('?').unwrap().1.split('&').map(|p| p.split('=').next().unwrap()).collect();
    assert_eq!(datos, ["func", "pfid", "osID", "languageCode", "dch", "upCRD", "sort1", "numberOfResults"]);
    assert!(ruta.contains("upCRD=1"));
}

#[test]
fn version_de_windows_a_nvidia() {
    assert_eq!(version_nvidia("32.0.16.2147").as_deref(), Some("621.47"));
    assert_eq!(version_nvidia("31.0.15.3179").as_deref(), Some("531.79"));
    assert_eq!(version_nvidia("32.0.16.2147.1"), None);
    assert_eq!(version_nvidia("x"), None);
}
