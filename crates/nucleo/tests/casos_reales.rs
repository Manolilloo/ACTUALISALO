//! Los casos de la sección 9 de la especificación, con datos vistos en el PC de pruebas.

mod comun;
use comun::*;
use nucleo::inventario::registro::{interpretar, Cruda};
use nucleo::modelo::*;
use nucleo::{identidad, textos};

/// Un programa y lo que dice WinGet de él.
fn caso(nombre: &str, registro: &str, catalogo: (&str, &str, &str, bool)) -> Resultado {
    let (id, instalada, disponible, ofrecida) = catalogo;
    con_winget(&[programa("cod", nombre, registro, "")], vec![candidato(id, "cod", instalada, disponible, ofrecida)])
}

fn unica(r: &Resultado) -> &Fila {
    assert_eq!((r.filas.len(), r.apartadas.len()), (1, 0), "{r:#?}");
    &r.filas[0]
}

#[test]
fn saltos_de_rama_sin_marcar() {
    for (nombre, registro, catalogo) in [
        ("MySQL Server 8.0", "8.0.46", ("Oracle.MySQL", "8.0.46", "8.4.9", true)),
        ("NVIDIA CUDA Toolkit 12.9", "12.9", ("Nvidia.CUDA", "12.9", "13.5", true)),
        ("Miniconda3 py310_25.1.1-2 (Python 3.10.16 64-bit)", "py310_25.1.1-2", ("Anaconda.Miniconda3", "py310_25.1.1-2", "py314_26.10.0-0", true)),
    ] {
        let r = caso(nombre, registro, catalogo);
        let f = unica(&r);
        assert_eq!((f.estado, f.marcada, motivo(f)), (Estado::SaltoDeRama, false, "salto_de_rama"), "{nombre}");
    }
}

#[test]
fn numeraciones_que_no_se_comparan() {
    for (nombre, registro, catalogo) in [
        ("Discord", "2.0.101652", ("Discord.Discord", "2.0.101652", "1.0.9274", false)),
        ("Razer Synapse", "4.0.896", ("RazerInc.RazerInstaller", "4.0.896", "2.6.0.890", false)),
    ] {
        let r = caso(nombre, registro, catalogo);
        let f = unica(&r);
        assert_eq!((f.estado, motivo(f), f.marcable, f.accion), (Estado::Dudoso, "no_comparable", false, Accion::Ninguna), "{nombre}");
        assert_eq!((r.cobertura.dudosos, r.cobertura.comprobados), (1, 0));
    }
}

#[test]
fn brave_mas_nuevo_que_el_catalogo() {
    for catalogo in ["158.1.99.4", "159.1.100.1"] {
        let r = caso("Brave", "159.1.101.66", ("Brave.Brave", "159.1.101.66", catalogo, false));
        assert!(r.filas.is_empty() && r.apartadas.is_empty());
        assert_eq!(r.cobertura.comprobados, 1);
    }
}

#[test]
fn anydesk_se_interpreta() {
    let r = caso("AnyDesk", "ad 9.0.17", ("AnyDesk.AnyDesk", "ad 9.0.17", "9.8.5", true));
    let f = unica(&r);
    assert_eq!((f.estado, f.marcada), (Estado::Actualizacion, true));
    let r = caso("AnyDesk", "ad 9.8.5", ("AnyDesk.AnyDesk", "ad 9.8.5", "9.8.5", false));
    assert!(r.filas.is_empty());
}

fn obs(subclave: &str, icono: &str, version_exe: Option<&str>) -> Instalado {
    let c = Cruda { nombre: Some("OBS Studio".into()), fabricante: Some("OBS Project".into()), icono: Some(icono.into()), ..Default::default() };
    interpretar("hklm64:obs", subclave, Ambito::Equipo, c, |_| version_exe.map(String::from))
}

#[test]
fn obs_sin_version_registrada() {
    let icono = r"C:\Program Files\obs-studio\bin\64bit\obs64.exe";
    // Con el ejecutable a mano, su versión.
    let i = obs("OBS Studio", icono, Some("32.1.0.0"));
    let r = con_winget(&[i], vec![candidato("OBSProject.OBSStudio", "obs studio", "Unknown", "32.1.2", true)]);
    let f = unica(&r);
    assert_eq!((f.estado, f.instalada.as_deref()), (Estado::Actualizacion, Some("32.1.0.0")));
    assert!(f.avisos.iter().any(|a| a.codigo == "version_del_ejecutable"));
    // Sin él, dudoso.
    let i = obs("OBS Studio", icono, None);
    let r = con_winget(&[i], vec![candidato("OBSProject.OBSStudio", "obs studio", "Unknown", "33.0.3", true)]);
    assert_eq!((unica(&r).estado, motivo(unica(&r))), (Estado::Dudoso, "instalada_desconocida"));
}

/// En el PC de pruebas OBS viene de Steam: instalarlo con WinGet dejaría dos copias.
#[test]
fn obs_instalado_por_steam() {
    let i = obs("Steam App 1905180", r"C:\Steam\steam\games\icono.ico", None);
    assert_eq!((i.gestor, i.oculto), (Gestor::Steam, Some(MotivoOculto::JuegoDeLauncher)));
    let r = con_winget(&[i], vec![candidato("OBSProject.OBSStudio", "steam app 1905180", "Unknown", "33.0.3", true)]);
    let f = unica(&r);
    assert_eq!((f.estado, motivo(f), f.marcada), (Estado::Dudoso, "lo_gestiona_steam", false));
}

#[test]
fn teams_y_outlook_segun_quien_los_gestiona() {
    let caso = |gestor, store: Option<EstadoProveedor>| {
        let inv = [
            appx("msteams_8wekyb3d8bbwe", "Microsoft Teams", "25212.2204.3869.2204", gestor),
            appx("microsoft.outlookforwindows_8wekyb3d8bbwe", "Outlook", "1.2025.806.300", gestor),
        ];
        let cands = vec![
            de_familia(candidato("Microsoft.Teams", "", "25212.2204.3869.2204", "26304.1215.5447.8183", true), "MSTeams_8wekyb3d8bbwe"),
            de_familia(candidato("Microsoft.Outlook", "", "1.2025.806.300", "1.2026.1201.200", true), "Microsoft.OutlookForWindows_8wekyb3d8bbwe"),
        ];
        let claves = inv.iter().map(|i| i.clave.clone()).collect();
        let mut p = vec![parcial("winget", bien(), Some(Respuesta { candidatos: cands, ..Default::default() }), &[])];
        if let Some(e) = store {
            let r = matches!(e, EstadoProveedor::Correcto { .. }).then(|| Respuesta { comprobados: claves, ..Default::default() });
            p.push(parcial("store", e, r, &[&inv[0], &inv[1]]));
        }
        resultado(&inv, &p)
    };
    // Los gestiona la Store y dice que no hay nada: manda ella y se explica.
    let r = caso(Gestor::Store, Some(bien()));
    assert_eq!((r.filas.len(), r.apartadas.len(), r.cobertura.comprobados), (0, 2, 2));
    assert!(r.apartadas.iter().all(|f| motivo(f) == "lo_gestiona_store"));
    // La Store no ha respondido: no se sabe.
    let r = caso(Gestor::Store, Some(EstadoProveedor::TiempoAgotado));
    assert!(r.filas.len() == 2 && r.filas.iter().all(|f| f.estado == Estado::Dudoso && motivo(f) == "store_sin_comprobar" && !f.marcada));
    assert_eq!(r.cobertura.comprobados, 0);
    // En el PC de pruebas no llevan firma de la Store: la oferta de WinGet vale.
    let r = caso(Gestor::Instalador, Some(bien()));
    assert!(r.filas.len() == 2 && r.filas.iter().all(|f| f.estado == Estado::Actualizacion));
}

#[test]
fn flutter_y_spicetify_fuera_del_registro() {
    let t = Temporal::new("herramientas");
    let (flutter, spicetify) = (t.0.join(r"flutter\bin"), t.0.join("spicetify"));
    std::fs::create_dir_all(flutter.join("cache")).unwrap();
    std::fs::create_dir_all(&spicetify).unwrap();
    std::fs::write(flutter.join("flutter.bat"), "").unwrap();
    std::fs::write(flutter.join(r"cache\flutter.version.json"), r#"{"frameworkVersion":"3.50.3","channel":"stable"}"#).unwrap();
    std::fs::write(spicetify.join("spicetify.exe"), "").unwrap();
    let v = nucleo::inventario::herramientas::detectar(&[flutter, spicetify]);
    let visto: Vec<_> = v.iter().map(|i| (i.nombre.as_str(), i.version.as_deref(), i.oculto)).collect();
    assert_eq!(visto, [("Flutter", Some("3.50.3"), None), ("Spicetify", None, None)]);
    // Sin proveedor que los mire, se dice; no se dan por actualizados.
    let r = con_winget(&v, vec![]);
    assert_eq!(r.cobertura.sin_fuente, 2);
    assert!(!r.todo_al_dia());
}

#[test]
fn versiones_en_paralelo_se_conservan() {
    let ms = "Microsoft Corporation";
    let inv = vec![
        programa("{a1}", "Microsoft Visual C++ 2013 Redistributable (x64) - 12.0.40664", "12.0.40664.0", ms),
        programa("{a2}", "Microsoft Visual C++ 2013 Redistributable (x64) - 12.0.30501", "12.0.30501.0", ms),
        programa("{a3}", "Microsoft Visual C++ 2013 Redistributable (x86) - 12.0.40664", "12.0.40664.0", ms),
        programa("{a4}", "Microsoft Visual C++ 2005 Redistributable", "8.0.61001", ms),
        programa("{a5}", "Microsoft Visual C++ 2005 Redistributable", "8.0.50727.42", ms),
        programa("{b1}", "Microsoft .NET SDK 10.0.405 (x64)", "10.4.526.57119", ms),
        programa("{b2}", "Microsoft .NET SDK 8.0.133 (x64)", "8.1.3324.36610", ms),
        programa("{c1}", "Windows Software Development Kit - Windows 10.0.26100.8249", "10.1.26100.8249", ms),
        programa("{c2}", "Windows Software Development Kit - Windows 10.0.19041.5609", "10.1.19041.5609", ms),
    ];
    let n = inv.len();
    let unidos = identidad::unir_duplicados(inv);
    assert_eq!(unidos.len(), n);
    // Una novedad de una no se confunde con las otras.
    let r = con_winget(&unidos, vec![candidato("Microsoft.VCRedist.2013.x64", "{a1}", "12.0.40664.0", "12.0.40700.0", true)]);
    assert_eq!(unica(&r).clave_instalado.as_deref(), Some("hklm64:{a1}"));
}

/// El mismo producto visto en dos vistas del registro sí es un duplicado.
#[test]
fn duplicados_de_verdad_se_unen() {
    let a = programa("app", "App", "1.0", "Alguien");
    let b = Instalado { clave: "hklm32:app".into(), ..a.clone() };
    let otro_usuario = Instalado { clave: "hkcu:app".into(), ambito: Ambito::Usuario, ..a.clone() };
    let u = identidad::unir_duplicados(vec![a, b, otro_usuario]);
    assert_eq!(u.len(), 2);
    assert_eq!(u[0].duplicados, ["hklm32:app"]);
}

#[test]
fn componentes_ocultos_sin_perderlos() {
    // 432 entradas, 283 componentes, con las mezclas de marcas que se ven en un equipo real.
    let mut inv = vec![];
    for n in 0..432 {
        let mut c = Cruda { nombre: Some(format!("Entrada {n}")), version: Some("1.0".into()), ..Default::default() };
        match n {
            0..=259 => c.componente_sistema = true,
            260..=269 => c.padre = Some("Principal".into()),
            270..=277 => c.tipo_publicacion = Some("Security Update".into()),
            278..=282 => c.nombre = None,
            _ => {}
        }
        inv.push(interpretar(&format!("hklm64:{n}"), &n.to_string(), Ambito::Equipo, c, |_| None));
    }
    let r = con_winget(&inv, vec![candidato("X.Componente", "0", "1.0", "1.1", true)]);
    assert_eq!((r.inventario.total, r.inventario.visibles, r.inventario.ocultos.values().sum::<usize>()), (432, 149, 283));
    assert_eq!(r.inventario.ocultos[&MotivoOculto::ComponenteSistema], 260);
    // La novedad de un componente no ensucia la lista, pero queda anotada con su motivo.
    assert!(r.filas.is_empty());
    assert_eq!(motivo(&r.apartadas[0]), "componente_oculto");
    assert_eq!(r.cobertura.sin_fuente, 149);
}

#[test]
fn nunca_dice_que_todo_esta_al_dia_si_falta_algo() {
    let inv = [programa("a", "A", "1.0", ""), programa("b", "B", "1.0", "")];
    let al_dia = |codigo| candidato("X.Y", codigo, "1.0", "1.0", false);
    let r = con_winget(&inv, vec![al_dia("a")]);
    assert!(!r.todo_al_dia());
    assert_eq!(textos::cobertura(&r), "1 comprobados, 1 sin fuente de actualización, 0 dudosos · ningún proveedor ha fallado");
    assert!(con_winget(&inv, vec![al_dia("a"), al_dia("b")]).todo_al_dia());
    let fallido = parcial("winget", EstadoProveedor::Fallido { motivo: Aviso::new("winget_ausente") }, None, &[&inv[0], &inv[1]]);
    let r = resultado(&inv, &[fallido]);
    assert!(!r.todo_al_dia());
    assert_eq!((r.cobertura.sin_comprobar, r.cobertura.sin_fuente), (2, 0));
    assert!(textos::cobertura(&r).contains("han fallado: winget"));
}
