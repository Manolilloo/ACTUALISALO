//! Portables de mentira: archivos vacíos en una carpeta temporal y versiones preparadas.

mod comun;
use comun::*;
use nucleo::actualizar::plan::planificar;
use nucleo::modelo::*;
use nucleo::politicas::{seleccionar, Seleccion};
use nucleo::proveedores::portables::{carpeta_valida, Portables, CONOCIDOS};
use nucleo::proveedores::{Cancelacion, Fallo, Proveedor};
use std::path::Path;

fn poner(t: &Temporal, archivos: &[&str]) {
    for a in archivos {
        let p = t.0.join(a);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "").unwrap();
    }
}

/// Versión de cada archivo, por el principio de su nombre.
fn consultar(t: &Temporal, versiones: &[(&str, &str)], catalogo: Result<&[(&str, &str)], Aviso>) -> Result<Respuesta, Fallo> {
    let version = |p: &Path| {
        let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
        versiones.iter().find(|(a, _)| n.starts_with(a)).map(|(_, v)| v.to_string())
    };
    Portables { carpeta: t.0.to_string_lossy().into_owned() }.consultar_con(&Cancelacion::default(), &version, &|ids| {
        let c = catalogo.clone()?;
        Ok(c.iter().filter(|(id, _)| ids.contains(id)).map(|(a, b)| (a.to_string(), b.to_string())).collect())
    })
}

fn codigos(r: &Respuesta) -> Vec<&str> {
    r.avisos.iter().map(|a| a.codigo.as_str()).collect()
}

const CATALOGO: &[(&str, &str)] = &[("Rufus.Rufus", "4.16"), ("CPUID.CPU-Z", "3.02.1"), ("REALiX.HWiNFO", "8.60"), ("TechPowerUp.GPU-Z", "2.72.0")];

#[test]
fn avisa_de_los_que_tienen_version_nueva() {
    let t = Temporal::new("portables-nuevas");
    poner(&t, &["rufus-4.11p.exe", "HWiNFO/HWiNFO64.exe", "HWiNFO/leeme.txt", "varios/cpu/cpuz_x64.exe", "GPU-Z.2.72.0.exe", "otro.exe"]);
    let r = consultar(&t, &[("rufus", "4.11.2285.0"), ("hwinfo", "8.60.5900.0"), ("cpuz", "3.0.2.1"), ("gpu-z", "2.72.0.0")], Ok(CATALOGO)).unwrap();
    assert_eq!(r.avisos[0].datos, ["Rufus, CPU-Z, GPU-Z, HWiNFO"]);
    // Aunque haya un Rufus instalado, no es el mismo.
    let inv = [programa("rufus", "Rufus", "4.16", "pbatard")];
    let mut r = resultado(&inv, &[parcial("portables", bien(), Some(r), &[])]);
    let [f] = &r.filas[..] else { panic!("{:?}", r.filas) };
    assert_eq!((f.id.as_str(), f.nombre.as_str(), f.disponible.as_deref()), ("portables:Rufus.Rufus", "Rufus portable", Some("4.16")));
    assert!(f.clave_instalado.is_none() && f.detalle.novedades_url.as_deref() == Some("https://rufus.ie/"));
    // Solo avisa: no hay manera de instalarlo desde aquí.
    let ids = [f.id.clone()];
    assert!(!f.marcable && planificar(&r.filas, &inv, &ids, &ids).ordenes.is_empty());
    seleccionar(&mut r.filas, Seleccion::Todo);
    assert!(!r.filas[0].marcada);
}

#[test]
fn lo_que_no_se_puede_comparar_es_dudoso() {
    let t = Temporal::new("portables-dudosos");
    poner(&t, &["rufus.exe", "DiskInfo64.exe"]);
    let r = consultar(&t, &[("diskinfo", "9.9.5.0")], Ok(CATALOGO)).unwrap();
    let r = resultado(&[], &[parcial("portables", bien(), Some(r), &[])]);
    assert_eq!(r.filas.len(), 2, "uno sin versión y otro que no está en el catálogo");
    assert!(r.filas.iter().all(|f| f.estado == Estado::Dudoso && !f.marcable && !f.marcada));
}

#[test]
fn si_falla_el_catalogo_no_afecta_al_resto() {
    let t = Temporal::new("portables-fallo");
    poner(&t, &["rufus.exe"]);
    let e = consultar(&t, &[("rufus", "4.11")], Err(Aviso::new("winget_ausente"))).unwrap_err();
    assert_eq!(e, Fallo::Error(Aviso::new("winget_ausente")));
    let inv = [programa("otra", "Otra", "1.0", "")];
    let winget = Respuesta { candidatos: vec![candidato("X.Otra", "otra", "1.0", "1.1", true)], ..Default::default() };
    let caido = EstadoProveedor::Fallido { motivo: Aviso::new("winget_ausente") };
    let r = resultado(&inv, &[parcial("winget", bien(), Some(winget), &[&inv[0]]), parcial("portables", caido, None, &[])]);
    assert!(r.filas.len() == 1 && r.filas[0].marcada && r.cobertura.fallos == ["portables"]);
}

#[test]
fn solo_mira_la_carpeta_indicada() {
    let nunca = |_: &Path| -> Option<String> { panic!("no debe mirar ningún archivo") };
    let pedir = |carpeta: &str| Portables { carpeta: carpeta.into() }.consultar_con(&Cancelacion::default(), &nunca, &|_| panic!("ni preguntar"));
    assert_eq!(pedir("  "), Err(Fallo::NoAplica));
    for mala in [r"C:\", r"\\servidor\portables", "portables", r"C:\no existe de verdad\portables"] {
        assert!(matches!(pedir(mala), Err(Fallo::Error(a)) if a.codigo == "portables_sin_carpeta"), "{mala}");
    }
    assert!(carpeta_valida(r"D:\Portables").is_some());

    let t = Temporal::new("portables-hondo");
    poner(&t, &["a/b/rufus.exe", "a/b/c/cpuz.exe"]);
    let r = consultar(&t, &[("rufus", "4.16"), ("cpuz", "1.0")], Ok(CATALOGO)).unwrap();
    assert_eq!(r.avisos[0].datos, ["Rufus"], "no baja sin límite");
}

#[test]
fn no_confunde_nombres_parecidos() {
    let t = Temporal::new("portables-nombres");
    poner(&t, &["rufus-manual.exe", "rufusito.exe", "cpuz_x64_copia.exe", "hwinfo.exe", "gpu-z-installer.exe", "rufus-4.16.txt"]);
    let r = consultar(&t, &[], Ok(CATALOGO)).unwrap();
    assert!(r.candidatos.is_empty());
    assert_eq!(codigos(&r), ["portables_ninguno"], "y no dice que esté todo al día");
}

#[test]
fn de_varias_copias_cuenta_la_mas_nueva() {
    let t = Temporal::new("portables-copias");
    poner(&t, &["rufus-4.11.exe", "nuevo/rufus-4.16.exe"]);
    let r = consultar(&t, &[("rufus-4.11", "4.11.0.0"), ("rufus-4.16", "4.16.0.0")], Ok(CATALOGO)).unwrap();
    assert!(r.candidatos.is_empty());
}

#[test]
fn compara_bien_los_numeros() {
    let t = Temporal::new("portables-numeros");
    poner(&t, &["gpu-z.exe", "cpuz.exe"]);
    let nuevas = |gpuz: &str, cpuz: &str| -> Vec<String> {
        let r = consultar(&t, &[("gpu-z", gpuz), ("cpuz", cpuz)], Ok(&[("TechPowerUp.GPU-Z", "2.70.0"), ("CPUID.CPU-Z", "3.02.1")])).unwrap();
        r.candidatos.into_iter().map(|c| c.id).collect()
    };
    assert_eq!(nuevas("2.7.0.0", "3.0.2.1"), ["TechPowerUp.GPU-Z"], "2.7 no es 2.70");
    assert_eq!(nuevas("2.70.0.0", "3.0.2.0"), ["CPUID.CPU-Z"]);
    assert_eq!(nuevas("2.71.0.0", "2.1.6.0"), ["CPUID.CPU-Z"]);
    assert!(nuevas("2.70.0.0", "3.0.3.0").is_empty(), "una más nueva que el catálogo no se toca");
}

#[test]
fn la_lista_es_coherente() {
    for c in &CONOCIDOS {
        assert!(nucleo::abrir::enlace_valido(c.pagina) && !c.nombre.is_empty(), "{}", c.id);
    }
    assert!(!Portables { carpeta: String::new() }.reutilizable());
}
