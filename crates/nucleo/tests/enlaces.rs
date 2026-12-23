//! Programas que WinGet no enlaza al listarlos todos porque varios paquetes declaran su código.
//! Códigos, nombres y versiones del catálogo vistos el 16-12-2026.

mod comun;
use comun::*;
use nucleo::modelo::*;
use nucleo::proveedores::winget::{elegir, mismo_producto, sin_enlazar, Parecido};

const CATALOGO: [(&str, &str, &str, &str); 17] = [
    // Identificador, nombre, código que declara, versión.
    ("Brave.Brave", "Brave", "bravesoftware brave-browser", "159.1.101.63"),
    ("Brave.Brave.Beta", "Brave Beta", "bravesoftware brave-browser", "159.1.102.66"),
    ("Brave.Brave.Nightly", "Brave Nightly", "bravesoftware brave-browser", "159.1.103.7"),
    ("Discord.Discord", "Discord", "discord", "1.0.9274"),
    ("Discord.Discord.arm64", "Discord (arm64)", "discord", "1.0.66"),
    ("c0re100.qBittorrent-Enhanced-Edition", "qBittorrent Enhanced Edition", "qbittorrent", "5.3.1.10"),
    ("qBittorrent.qBittorrent", "qBittorrent", "qbittorrent", "5.3.1"),
    ("qBittorrent.qBittorrent.Beta", "qBittorrent Beta", "qbittorrent", "5.0.0"),
    ("qBittorrent.qBittorrent.lt2", "qBittorrent (libtorrent 2)", "qbittorrent", "5.2.4"),
    ("Google.Chrome.Dev.EXE", "Google Chrome Dev (EXE)", "google chrome", "161.0.8212.0"),
    ("Google.Chrome.EXE", "Google Chrome (EXE)", "google chrome", "159.0.8154.108"),
    ("RiotGames.Valorant.EU", "VALORANT (Europe server)", "riot game valorant.live", "Unknown"),
    ("RiotGames.Valorant.NA", "VALORANT (North America server)", "riot game valorant.live", "Unknown"),
    ("Google.AndroidStudio", "Android Studio", "android studio", "2026.2.3.6"),
    ("Google.AndroidStudio.Canary", "Android Studio Canary", "android studio", "2026.3.1.1"),
    ("Microsoft.VCRedist.2005.x64", "Microsoft Visual C++ 2005 Redistributable (x64)", "{ad8a}", "8.0.61000"),
    ("Microsoft.VCRedist.2005.x86", "Microsoft Visual C++ 2005 Redistributable (x86)", "{710f}", "8.0.61001"),
];

fn parecidos() -> Vec<Parecido> {
    CATALOGO.iter().map(|(id, nombre, ..)| Parecido { id: (*id).into(), nombre: (*nombre).into() }).collect()
}

/// WinGet enlaza el paquete que se le pida si declara el código, sea o no el producto correcto.
fn winget(i: &Instalado, id: &str) -> Result<Option<Candidato>, ()> {
    let (_, nombre, codigo, version) = CATALOGO.iter().find(|p| p.0 == id).unwrap();
    let suyo = i.codigo.as_deref() == Some(*codigo);
    let instalada = i.version.clone().unwrap_or_default();
    Ok(suyo.then(|| Candidato { nombre: (*nombre).into(), ..candidato(id, codigo, &instalada, version, *version > instalada.as_str()) }))
}

/// Busca, une y evalúa como en una búsqueda real.
fn buscar(inventario: &[Instalado]) -> Resultado {
    let propios: Vec<_> = inventario.iter().collect();
    let (candidatos, error) = elegir(&sin_enlazar(&propios, inventario, &[]), &parecidos(), winget);
    assert!(error.is_none());
    con_winget(inventario, candidatos)
}

#[test]
fn los_tres_casos_que_faltaban() {
    let r = buscar(&[
        programa("BraveSoftware Brave-Browser", "Brave", "159.1.101.66", "Los creadores de Brave"),
        programa("Discord", "Discord", "2.0.101652", "Discord Inc."),
        programa("qBittorrent", "qBittorrent", "5.3.0", "The qBittorrent project"),
    ]);
    let filas: Vec<_> = r.filas.iter().map(|f| (f.id.as_str(), f.estado, f.disponible.as_deref().unwrap(), f.marcada, motivo(f))).collect();
    assert_eq!(
        filas,
        [
            ("winget:qBittorrent.qBittorrent", Estado::Actualizacion, "5.3.1", true, ""),
            ("winget:Discord.Discord", Estado::Dudoso, "1.0.9274", false, "no_comparable"),
        ]
    );
    // Brave está comprobado y al día, no «sin fuente».
    assert_eq!((r.cobertura.comprobados, r.cobertura.dudosos, r.cobertura.sin_fuente), (2, 1, 0));
}

#[test]
fn chrome_nunca_cambia_de_canal() {
    let chrome = programa("Google Chrome", "Google Chrome", "159.0.8154.59", "Google LLC");
    let r = buscar(std::slice::from_ref(&chrome));
    assert_eq!(r.filas.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["winget:Google.Chrome.EXE"]);
    // Si el catálogo solo tuviera el canal Dev, se queda sin fuente.
    let dev = [Parecido { id: "Google.Chrome.Dev.EXE".into(), nombre: "Google Chrome Dev (EXE)".into() }];
    assert!(elegir(&[&chrome], &dev, winget).0.is_empty());
}

#[test]
fn sin_senal_fiable_se_queda_sin_fuente() {
    let r = buscar(&[
        // Seis paquetes, uno por región: no se sabe cuál es.
        programa("Riot Game valorant.live", "VALORANT", "", "Riot Games, Inc"),
        // El catálogo tiene «Razer Synapse 4», que no declara este código.
        programa("Razer Synapse", "Razer Synapse", "4.0.896", "Razer Inc."),
        // Mismo nombre, otro código.
        programa("otro", "Discord", "2.0.101652", "Discord Inc."),
    ]);
    assert!(r.filas.is_empty() && r.apartadas.is_empty());
    assert_eq!(r.cobertura.sin_fuente, 3);
}

#[test]
fn dos_paquetes_confirmados_no_valen() {
    let i = programa("x", "Programa", "1.0", "");
    let dos = [("A.Programa", "Programa"), ("B.Programa", "Programa")].map(|(id, n)| Parecido { id: id.into(), nombre: n.into() });
    let confirma = |_: &Instalado, id: &str| Ok::<_, ()>(Some(candidato(id, "x", "1.0", "2.0", true)));
    assert!(elegir(&[&i], &dos, confirma).0.is_empty());
    assert_eq!(elegir(&[&i], &dos[..1], confirma).0.len(), 1);
}

/// Visto con Visual C++ 2013: WinGet enlaza la otra versión instalada, no la que se pregunta.
#[test]
fn enlace_con_otra_instalacion_no_vale() {
    let i = programa("{050d}", "Microsoft Visual C++ 2013 Redistributable (x64) - 12.0.30501", "12.0.30501.0", "");
    let p = [Parecido { id: "Microsoft.VCRedist.2013.x64".into(), nombre: "Microsoft Visual C++ 2013 Redistributable (x64)".into() }];
    let (v, _) = elegir(&[&i], &p, |_, id| Ok::<_, ()>(Some(candidato(id, "{042d}", "12.0.40664.0", "12.0.40664.0", false))));
    assert!(v.is_empty());
}

#[test]
fn visual_c_2005_respeta_la_arquitectura() {
    let r = [programa("{AD8A}", "Microsoft Visual C++ 2005 Redistributable (x64)", "8.0.61000", ""), programa("{710F}", "Microsoft Visual C++ 2005 Redistributable", "8.0.61001", "")];
    let propios: Vec<_> = r.iter().collect();
    let (v, _) = elegir(&propios, &parecidos(), winget);
    let pares: Vec<_> = v.iter().map(|c| (c.clave_instalado.as_deref().unwrap(), c.id.as_str())).collect();
    assert_eq!(pares, [("hklm64:{ad8a}", "Microsoft.VCRedist.2005.x64"), ("hklm64:{710f}", "Microsoft.VCRedist.2005.x86")]);
}

#[test]
fn nombres() {
    let igual = |instalado: &str, id: &str, nombre: &str| mismo_producto(instalado, &Parecido { id: id.into(), nombre: nombre.into() });
    assert!(igual("MSI Afterburner 4.6.6", "Guru3D.Afterburner", "MSI Afterburner"));
    assert!(igual("Programa (64-bit)", "A.Programa", "Programa (x64)"));
    assert!(!igual("Programa (x64)", "A.Programa", "Programa (x86)"));
    assert!(!igual("Programa", "A.Programa", "Programa (arm64)"));
    // El canal solo se ve en el identificador.
    assert!(!igual("Programa", "A.Programa.Nightly", "Programa"));
    assert!(igual("Programa Nightly", "A.Programa.Nightly", "Programa Nightly"));
    // Un fabricante puede llamarse como un canal.
    assert!(igual("Programa", "Beta.Programa", "Programa"));
    assert!(!igual("", "A.B", ""));
}

#[test]
fn un_error_solo_afecta_a_su_programa() {
    let inv = [programa("Discord", "Discord", "2.0.101652", ""), programa("qBittorrent", "qBittorrent", "5.3.0", "")];
    let (v, error) = elegir(&[&inv[0], &inv[1]], &parecidos(), |i, id| if i.nombre == "Discord" { Err(()) } else { winget(i, id) });
    assert_eq!(v.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["qBittorrent.qBittorrent"]);
    assert!(error.is_some());
}

#[test]
fn solo_se_repesca_lo_que_falta() {
    let inv = [programa("Git_is1", "Git", "2.45.1", ""), programa("Discord", "Discord", "2.0.101652", "")];
    let propios: Vec<_> = inv.iter().collect();
    let faltan = sin_enlazar(&propios, &inv, &[candidato("Git.Git", "git_is1", "2.45.1", "2.56.1.2", true)]);
    assert_eq!(faltan.iter().map(|i| i.nombre.as_str()).collect::<Vec<_>>(), ["Discord"]);
}

/// Android Studio se registra como «2026.2» aunque tenga instalada la 2026.2.3.
#[test]
fn version_registrada_a_medias() {
    let r = buscar(&[programa("Android Studio", "Android Studio", "2026.2", "Google LLC")]);
    let f = &r.filas[0];
    assert_eq!((f.estado, motivo(f), f.marcable), (Estado::Dudoso, "version_incompleta", true));
    assert!(!f.marcada, "se puede elegir a mano, pero no sale marcada");
    // Una cifra de diferencia es una actualización corriente.
    let r = con_winget(&[programa("x", "X", "9.1", "")], vec![candidato("X.X", "x", "9.1", "9.1.1", true)]);
    assert_eq!(r.filas[0].estado, Estado::Actualizacion);
}
