//! iCUE, G HUB, Razer Synapse, MSI Center y MSI Afterburner.

mod comun;
use comun::*;
use nucleo::abrir;
use nucleo::actualizar::plan::planificar;
use nucleo::modelo::*;
use nucleo::proveedores::fabricantes::Fabricantes;
use nucleo::proveedores::{Cancelacion, Fallo, Proveedor};

fn inventario() -> Vec<Instalado> {
    vec![
        programa("icue", "Corsair iCUE5 Software", "5.31.112", "Corsair"),
        programa("ghub", "Logitech G HUB", "2026.7.1", "Logitech"),
        programa("synapse", "Razer Synapse", "4.0.896", "Razer Inc."),
        programa("msi", "MSI Center SDK", "2.0.70", "MSI"),
        programa("afterburner", "MSI Afterburner 4.6.5", "4.6.5", "MSI Co., LTD"),
    ]
}

fn ofertas() -> Vec<Candidato> {
    vec![
        candidato("Corsair.iCUE.5", "icue", "5.31.112", "5.54.46", true),
        candidato("Logitech.GHUB", "ghub", "2026.7.1", "2026.8.1032159", true),
        candidato("MSI.MSICenter", "msi", "2.0.70", "2.0.72", true),
        candidato("Guru3D.Afterburner", "afterburner", "4.6.5", "4.6.6", true),
    ]
}

fn buscar(winget: Vec<Candidato>) -> Resultado {
    let inv = inventario();
    let suyo = Fabricantes.consultar(&inv, &Cancelacion::default()).unwrap();
    resultado(&inv, &[parcial("winget", bien(), Some(Respuesta { candidatos: winget, ..Default::default() }), &[]), parcial("fabricantes", bien(), Some(suyo), &[&inv[2]])])
}

fn fila<'a>(r: &'a Resultado, id: &str) -> &'a Fila {
    r.filas.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("falta {id}"))
}

#[test]
fn cada_una_con_su_boton() {
    let r = buscar(ofertas());
    for (id, destino) in [("winget:Corsair.iCUE.5", Destino::Icue), ("winget:MSI.MSICenter", Destino::MsiCenter), ("fabricantes:razer-synapse", Destino::RazerSynapse)] {
        let f = fila(&r, id);
        assert_eq!((f.accion, f.marcable, f.marcada), (Accion::AbrirApp(destino), false, false), "{id}");
        // Aunque alguien lo pida, no se instala.
        let ids = [id.to_string()];
        assert!(planificar(&r.filas, &inventario(), &ids, &ids).ordenes.is_empty());
    }
    for id in ["winget:Logitech.GHUB", "winget:Guru3D.Afterburner"] {
        assert!(fila(&r, id).marcada, "{id}");
    }
    assert_eq!(fila(&r, "winget:Logitech.GHUB").avisos[0].codigo, "fabricante_corta");
    assert_eq!(fila(&r, "fabricantes:razer-synapse").estado, Estado::Dudoso);
}

/// Si algún día WinGet enlaza Synapse, sigue habiendo una sola fila y no se compara con su instalador.
#[test]
fn synapse_sale_una_sola_vez() {
    let mut v = ofertas();
    v.push(candidato("RazerInc.RazerInstaller.Synapse4", "synapse", "4.0.896", "4.9.0", true));
    let r = buscar(v);
    let suyas: Vec<_> = r.filas.iter().filter(|f| f.clave_instalado.as_deref() == Some("hklm64:synapse")).map(|f| f.id.as_str()).collect();
    assert_eq!(suyas, ["fabricantes:razer-synapse"]);
    assert_eq!(r.cobertura.dudosos, 1);
}

#[test]
fn si_winget_falla_lo_demas_sigue() {
    let inv = inventario();
    let suyo = Fabricantes.consultar(&inv, &Cancelacion::default()).unwrap();
    let caido = EstadoProveedor::Fallido { motivo: Aviso::new("winget_ausente") };
    let r = resultado(&inv, &[parcial("winget", caido, None, &inv.iter().collect::<Vec<_>>()), parcial("fabricantes", bien(), Some(suyo), &[&inv[2]])]);
    assert_eq!(r.filas.len(), 1);
    assert_eq!((r.cobertura.dudosos, r.cobertura.sin_comprobar), (1, 4));
}

#[test]
fn no_se_confunde_con_otros_programas() {
    for (nombre, fabricante) in [("Razer Synapse Helper", "Razer Inc."), ("Razer Cortex", "Razer Inc."), ("Razer Synapse", "Otro"), ("Razer Synapse", "")] {
        let r = Fabricantes.consultar(&[programa("x", nombre, "1.0", fabricante)], &Cancelacion::default());
        assert_eq!(r, Err(Fallo::NoAplica), "{nombre} de {fabricante}");
    }
    for nombre in ["Razer Synapse", "Razer Synapse 4", "Razer Synapse 3"] {
        assert!(Fabricantes.consultar(&[programa("x", nombre, "1.0", "Razer Inc.")], &Cancelacion::default()).is_ok(), "{nombre}");
    }
}

#[test]
fn los_botones_solo_abren_destinos_conocidos() {
    let t = Temporal::new("fabricantes-menu");
    let carpeta = t.0.join(r"Programs\Razer");
    std::fs::create_dir_all(&carpeta).unwrap();
    assert_eq!(abrir::acceso_directo(&t.0, &["Razer Synapse.lnk"]), None);
    std::fs::write(carpeta.join("Razer Synapse Falso.lnk"), "").unwrap();
    assert_eq!(abrir::acceso_directo(&t.0, &["Razer Synapse.lnk"]), None);
    std::fs::write(carpeta.join("razer synapse.lnk"), "").unwrap();
    assert_eq!(abrir::acceso_directo(&t.0, &["Razer Synapse.lnk"]), Some(carpeta.join("razer synapse.lnk")));
    // iCUE lo pone fuera de `Programs`.
    std::fs::create_dir_all(t.0.join(r"Corsair\iCUE")).unwrap();
    std::fs::write(t.0.join(r"Corsair\iCUE\iCUE.lnk"), "").unwrap();
    assert_eq!(abrir::acceso_directo(&t.0, &["iCUE.lnk"]), Some(t.0.join(r"Corsair\iCUE\iCUE.lnk")));
    // En un equipo sin ellas se abre la página oficial.
    for d in [Destino::Icue, Destino::RazerSynapse, Destino::MsiCenter] {
        let o = abrir::objetivo(d);
        let oficial = ["https://www.corsair.com/", "https://www.razer.com/", "ms-windows-store://pdp/"].iter().any(|p| o.starts_with(p));
        assert!(oficial || o.to_lowercase().ends_with(".lnk"), "{o}");
        assert!(nucleo::textos::existe(&format!("ui.abrir.{}", serde_json::to_value(d).unwrap().as_str().unwrap())));
    }
}
