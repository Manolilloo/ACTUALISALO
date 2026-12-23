//! Spotify con Spicetify. Los dos son de mentira: carpetas temporales y respuestas preparadas.

mod comun;
use comun::*;
use nucleo::actualizar::ejecutor::{Lote, Ritmo};
use nucleo::actualizar::lote::{preparar, Pedido};
use nucleo::actualizar::plan::{fase, planificar};
use nucleo::actualizar::spicetify::{Acciones, ConSpicetify, Plazos, Receta};
use nucleo::actualizar::*;
use nucleo::datos::Datos;
use nucleo::modelo::*;
use nucleo::proveedores::spicetify::{compatible_hasta, con_copia, interpretar, Publicada, Spicetify};
use nucleo::proveedores::{Cancelacion, Fallo};
use nucleo::spicetify::{estado, Apariencia, Rutas, CLAVE, PRIMERO};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const VIEJA: &str = "1.3.7.100.gaaaaaaaa";
const NUEVA: &str = "1.3.9.200.gbbbbbbbb";
const SPOTIFY: &str = "winget:Spotify.Spotify";
/// SHA-256 de «abc».
const HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

/// Como la respuesta real de GitHub para la 2.46.7, recortada.
fn publicacion(version: &str, hasta: &str) -> String {
    serde_json::json!({
        "tag_name": format!("v{version}"), "draft": false, "prerelease": false,
        "published_at": "2026-11-12T17:03:47Z",
        "html_url": format!("https://github.com/spicetify/cli/releases/tag/v{version}"),
        "body": format!("### Enhancements\r\n\r\n## Compatibility\r\n- Spotify for **macOS**: `1.2.14` -> `1.3.9`\r\n- Spotify for **Linux**: `1.2.14` -> `1.3.8`\r\n- Spotify for **Windows/Microsoft Store**: `1.2.14` -> `{hasta}`\r\n\t- You may need to apply spicetify every time you close **Microsoft Store** version of Spotify\r\n"),
        "assets": [
            { "name": format!("spicetify-{version}-windows-arm64.zip"), "size": 1, "digest": format!("sha256:{}", "0".repeat(64)) },
            { "name": format!("spicetify-{version}-windows-x64.zip"), "size": 3, "digest": format!("sha256:{HASH}") }
        ]
    })
    .to_string()
}

struct Equipo(Temporal);

impl Equipo {
    /// Spotify personalizado para la versión vieja.
    fn new(nombre: &str) -> Self {
        let e = Self(Temporal::new(&format!("spicetify-{nombre}")));
        e.escribir("Spotify/Spotify.exe", "");
        e.escribir("Spotify/prefs", &format!("a=1\napp.last-launched-version=\"{VIEJA}\"\n"));
        e.escribir("Spotify/Apps/xpui/spicetify-config.json", "{}");
        e.escribir("spicetify/config-xpui.ini", &format!("[Setting]\nspotify_path = {}\n\n[Backup]\nversion = {VIEJA}\nwith = 2.46.5\n", e.ruta("Spotify").display()));
        e.escribir("spicetify/Themes/mio/user.css", "mi tema");
        e.escribir("spicetify/Backup/xpui.spa", "");
        e.escribir("programa/spicetify.exe", "2.46.5");
        e.escribir("programa/jsHelper/a.js", "viejo");
        e
    }
    fn ruta(&self, r: &str) -> PathBuf {
        self.0 .0.join(r.replace('/', "\\"))
    }
    fn escribir(&self, r: &str, t: &str) {
        let p = self.ruta(r);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, t).unwrap();
    }
    fn rutas(&self) -> Rutas {
        Rutas { programa: Some(self.ruta("programa/spicetify.exe")), propia: self.ruta("programa"), datos: self.ruta("spicetify"), spotify: self.ruta("Spotify") }
    }
    /// Lo que hace Spotify al actualizarse: vuelven sus paquetes.
    fn llega_otro_spotify(&self) {
        self.escribir("Spotify/Apps/xpui.spa", "");
    }
    fn inventario(&self, spotify: &str) -> Vec<Instalado> {
        let herramienta = Instalado { clave: CLAVE.into(), origen: Origen::Herramienta, ambito: Ambito::Usuario, codigo: None, ..programa("x", "Spicetify", "2.46.5", "Spicetify") };
        let spotify = Instalado { ambito: Ambito::Usuario, ..programa("Spotify", "Spotify", spotify, "Spotify AB") };
        vec![spotify, herramienta, programa("otra", "Otra", "1.0", "")]
    }
    fn consultar(&self, inventario: &[Instalado], respuesta: Result<String, Aviso>) -> Result<Respuesta, Fallo> {
        Spicetify { rutas: self.rutas() }.consultar_con(inventario, &|servidor, ruta| {
            assert_eq!((servidor, ruta), ("api.github.com", "/repos/spicetify/cli/releases/latest"));
            respuesta.clone().map(String::into_bytes)
        })
    }
    /// Búsqueda completa: WinGet ofrece Spotify y otra app, y Spicetify contesta lo que se le diga.
    fn buscar(&self, instalada: &str, ofrecida: &str, respuesta: Result<String, Aviso>) -> Resultado {
        let inv = self.inventario(instalada);
        let winget = Respuesta {
            candidatos: vec![candidato("Spotify.Spotify", "spotify", instalada, ofrecida, instalada != ofrecida), candidato("X.Otra", "otra", "1.0", "1.1", true)],
            ..Default::default()
        };
        let suyo = match self.consultar(&inv, respuesta) {
            Ok(r) => parcial("spicetify", bien(), Some(r), &[&inv[1]]),
            Err(Fallo::Error(motivo)) => parcial("spicetify", EstadoProveedor::Fallido { motivo }, None, &[&inv[1]]),
            Err(Fallo::NoAplica) => parcial("spicetify", EstadoProveedor::NoAplica, None, &[]),
        };
        resultado(&inv, &[parcial("winget", bien(), Some(winget), &[&inv[0], &inv[2]]), suyo])
    }
}

fn fila<'a>(r: &'a Resultado, id: &str) -> &'a Fila {
    r.filas.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("falta {id}: {:?}", r.filas.iter().map(|f| &f.id).collect::<Vec<_>>()))
}

fn tiene(f: &Fila, aviso: &str) -> bool {
    f.avisos.iter().any(|a| a.codigo == aviso)
}

// ---------- Buscar ----------

#[test]
fn lee_la_publicacion_real() {
    let p = interpretar(publicacion("2.46.7", "1.3.9").as_bytes()).unwrap();
    assert_eq!((p.version.as_str(), p.hasta.as_deref(), p.hash.as_deref(), p.tamano), ("2.46.7", Some("1.3.9"), Some(HASH), Some(3)));
    assert!(p.fecha.is_some() && p.enlace.is_some());
    for rara in ["{}", "no es json", r#"{"message":"rate limit"}"#] {
        assert_eq!(interpretar(rara.as_bytes()), None);
    }
    let buena = publicacion("2.46.7", "1.3.9");
    assert_eq!(interpretar(buena.replace("\"prerelease\":false", "\"prerelease\":true").as_bytes()), None, "nunca una beta");
    assert_eq!(interpretar(buena.replace("v2.46.7\"", "v2.46.7/../x\"").as_bytes()), None);
}

#[test]
fn sin_respuesta_de_github_vale_la_ultima_buena() {
    let e = Equipo::new("copia-github");
    let copia = e.ruta("github.json");
    let buena = publicacion("2.46.7", "1.3.9").into_bytes();
    let falla = || Err(Aviso::new("sin_red"));
    assert_eq!(con_copia(&copia, falla()).unwrap_err().codigo, "sin_red", "sin copia no se inventa");
    assert_eq!(con_copia(&copia, Ok(b"otra cosa".to_vec())).unwrap(), b"otra cosa");
    assert!(con_copia(&copia, falla()).is_err(), "lo que no se entiende no se guarda");
    con_copia(&copia, Ok(buena.clone())).unwrap();
    assert_eq!(con_copia(&copia, falla()).unwrap(), buena);
    assert!(con_copia(&copia, Err(Aviso::new("cancelado"))).is_err());
}

#[test]
fn si_cambian_las_notas_no_se_adivina() {
    let linea = "- Spotify for **Windows**: `1.2.14` -> `1.3.9`";
    assert_eq!(compatible_hasta(linea).as_deref(), Some("1.3.9"));
    for rara in [
        "",
        "- Spotify for **macOS**: `1.2.14` -> `1.3.9`",
        "- Spotify for **Windows**: 1.2.14 -> 1.3.9",
        "- Spotify for **Windows**: `1.2.14` -> `1.3.x`",
        "- Spotify for **Windows**: `1.3.9` -> `1.2.14`",
        "- Spotify for **Windows**: `1.2.14` -> `1.3.9` (broken on `1.3.8`)",
        "- Spotify for **Windows**: `1.2.14` -> `1.3.9`\n- Spotify for **Windows**: `1.2.14` -> `1.4.0`",
    ] {
        assert_eq!(compatible_hasta(rara), None, "{rara}");
    }
}

#[test]
fn spotify_solo_se_marca_si_consta_que_es_compatible() {
    let e = Equipo::new("marcar");
    e.escribir("spicetify/config-xpui.ini", &format!("[Backup]\nversion = {VIEJA}\nwith = 2.46.7\n"));
    let r = e.buscar(VIEJA, NUEVA, Ok(publicacion("2.46.7", "1.3.9")));
    let f = fila(&r, SPOTIFY);
    assert!(f.marcada && tiene(f, "spicetify_se_aplica"));

    // El caso real del 17-12-2026.
    let r = e.buscar(VIEJA, "1.3.13.2972.g6a2b09afd11e", Ok(publicacion("2.46.7", "1.3.9")));
    let f = fila(&r, SPOTIFY);
    assert!(!f.marcada && f.marcable && tiene(f, "spicetify_incompatible"), "se puede elegir a mano, pero no sale marcada");
    assert!(fila(&r, "winget:X.Otra").marcada);

    let sin_notas = publicacion("2.46.7", "1.3.9").replace("Compatibility", "").replace("Spotify for", "Para");
    assert!(tiene(fila(&e.buscar(VIEJA, NUEVA, Ok(sin_notas)), SPOTIFY), "spicetify_sin_confirmar"));
}

#[test]
fn si_falla_la_consulta_no_afecta_al_resto() {
    let e = Equipo::new("caida");
    for respuesta in [Err(Aviso::con("sin_red", "x")), Err(Aviso::con("respuesta_http", "403")), Ok("<html>".to_string())] {
        let r = e.buscar(VIEJA, NUEVA, respuesta);
        let f = fila(&r, SPOTIFY);
        assert!(!f.marcada && tiene(f, "spicetify_sin_comprobar"));
        assert!(fila(&r, "winget:X.Otra").marcada, "lo demás sigue igual");
        assert_eq!(r.cobertura.fallos, ["spicetify"]);
    }
}

#[test]
fn sin_personalizacion_spotify_es_una_app_mas() {
    let e = Equipo::new("sin-usar");
    e.escribir("spicetify/config-xpui.ini", "[Backup]\nversion =\nwith =\n");
    let r = e.buscar(VIEJA, "1.3.13.1.gc", Err(Aviso::new("no_debe_preguntar")));
    let f = fila(&r, SPOTIFY);
    assert!(f.marcada && f.avisos.is_empty());
    // Y sin Spicetify, el proveedor no pinta nada.
    let solo = [programa("Spotify", "Spotify", VIEJA, "")];
    assert_eq!(e.consultar(&solo, Err(Aviso::new("x"))), Err(Fallo::NoAplica));
    assert!(con_winget(&solo, vec![candidato("Spotify.Spotify", "spotify", VIEJA, NUEVA, true)]).filas[0].marcada);
}

#[test]
fn el_spotify_de_la_store_solo_se_avisa() {
    let e = Equipo::new("store");
    let mut inv = e.inventario(VIEJA);
    inv[0] = appx("SpotifyAB.SpotifyMusic_zpdnekdrzrea0", "Spotify", "1.3.7.0", Gestor::Store);
    let store = Respuesta { candidatos: vec![de_familia(candidato("SpotifyAB.SpotifyMusic_zpdnekdrzrea0", "", "1.3.7.0", "1.3.9.0", true), "SpotifyAB.SpotifyMusic_zpdnekdrzrea0")], ..Default::default() };
    let suyo = e.consultar(&inv, Ok(publicacion("2.46.5", "1.3.9"))).unwrap();
    let r = resultado(&inv, &[parcial("store", bien(), Some(store), &[]), parcial("spicetify", bien(), Some(suyo), &[])]);
    let f = fila(&r, "store:SpotifyAB.SpotifyMusic_zpdnekdrzrea0");
    assert!(!f.marcada && tiene(f, "spicetify_store"));
}

#[test]
fn ofrece_reparar_solo_si_spotify_se_ha_actualizado_solo() {
    let e = Equipo::new("reparar");
    let buena = || Ok(publicacion("2.46.5", "1.3.9"));
    let reparar = |r: &Resultado| r.filas.iter().find(|f| f.id == "spicetify:personalizacion").cloned();
    assert!(reparar(&e.buscar(NUEVA, NUEVA, buena())).is_none(), "sigue puesta");
    e.llega_otro_spotify();
    let f = reparar(&e.buscar(NUEVA, NUEVA, buena())).unwrap();
    assert!(f.marcada && f.nombre.starts_with("Reparar"), "{f:?}");
    assert_eq!((f.instalada.as_deref(), f.disponible.as_deref()), (Some(VIEJA), Some(NUEVA)));
    assert!(reparar(&e.buscar(VIEJA, VIEJA, buena())).is_none(), "la quitó el usuario");
    let f = reparar(&e.buscar("1.3.13.1.gc", "1.3.13.1.gc", buena())).unwrap();
    assert!(!f.marcada && tiene(&f, "spicetify_incompatible"));
}

#[test]
fn primero_spicetify_y_despues_spotify() {
    let e = Equipo::new("orden");
    let r = e.buscar(VIEJA, NUEVA, Ok(publicacion("2.46.7", "1.3.9")));
    let (s, p) = (fila(&r, SPOTIFY), fila(&r, "spicetify:cli"));
    assert!(s.marcada && p.marcada && tiene(s, PRIMERO));
    assert_eq!((p.instalada.as_deref(), p.disponible.as_deref()), (Some("2.46.5"), Some("2.46.7")));
    let inv = e.inventario(VIEJA);
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let plan = planificar(&r.filas, &inv, &ids(&[SPOTIFY, "spicetify:cli"]), &[]);
    let spotify = plan.ordenes.iter().find(|o| o.id == SPOTIFY).unwrap();
    assert_eq!((plan.ordenes.len(), &spotify.depende_de), (2, &ids(&["spicetify:cli"])));
    let solo = planificar(&r.filas, &inv, &ids(&[SPOTIFY, "winget:X.Otra"]), &[]);
    assert_eq!(solo.ordenes.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["winget:X.Otra"]);
    assert_eq!(solo.rechazadas[0].1.codigo, "spicetify_falta");
    let reparar = Orden { id: "spicetify:personalizacion".into(), proveedor: "spicetify".into(), paquete: "personalizacion".into(), ..spotify.clone() };
    assert!(fase(&reparar) > fase(spotify), "si se actualiza Spotify, reparar ya no hace falta");
}

/// Elegido a mano, aunque no conste como compatible.
#[test]
fn spicetify_va_antes_tambien_con_un_spotify_que_no_admite() {
    let e = Equipo::new("orden-a-mano");
    let r = e.buscar(VIEJA, NUEVA, Ok(publicacion("2.46.7", "1.3.1")));
    assert!(tiene(fila(&r, SPOTIFY), "spicetify_incompatible"));
    let inv = e.inventario(VIEJA);
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let pedir = |elegidas: &[&str]| preparar(&r, &inv, &Pedido { elegidas: ids(elegidas), ..Default::default() });
    let dos = pedir(&[SPOTIFY, "spicetify:cli"]);
    assert_eq!(dos.ordenes.iter().find(|o| o.id == SPOTIFY).unwrap().depende_de, ids(&["spicetify:cli"]));
    let solo = pedir(&[SPOTIFY]);
    assert!(solo.ordenes.len() == 1 && solo.ordenes[0].depende_de.is_empty(), "Spotify solo también se puede");
}

#[test]
fn un_salto_de_spicetify_no_se_marca() {
    let e = Equipo::new("salto");
    let r = e.buscar(VIEJA, NUEVA, Ok(publicacion("3.0.0", "1.3.9")));
    assert_eq!(fila(&r, "spicetify:cli").estado, Estado::SaltoDeRama);
    assert!(!fila(&r, "spicetify:cli").marcada && !fila(&r, SPOTIFY).marcada);
}

#[test]
fn sin_hash_publicado_no_se_ofrece_instalar() {
    let e = Equipo::new("sin-hash");
    let r = e.buscar(VIEJA, NUEVA, Ok(publicacion("2.46.7", "1.3.9").replace("sha256:ba", "md5:ba")));
    let f = fila(&r, "spicetify:cli");
    assert!(!f.marcable && tiene(f, "spicetify_sin_hash"));
    assert!(!fila(&r, SPOTIFY).marcada);
}

// ---------- Actualizar ----------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Averia {
    Nada,
    /// `apply` sale con error.
    Aplicar,
    /// Dice que bien, pero no ha cambiado nada.
    Miente,
    /// Aplica, pero Spotify se cierra solo.
    SpotifyCae,
    /// Ni aplica ni restaura.
    Todo,
    NoTermina,
    NoAbre,
    SinVersion,
    Elevado,
    HashMalo,
    PaqueteRaro,
    VersionRara,
    SinRed,
}

#[derive(Default)]
struct Visto {
    ordenes: Vec<String>,
    abierto: bool,
    roto: bool,
}

struct Falsas {
    raiz: PathBuf,
    averia: Averia,
    visto: Arc<Mutex<Visto>>,
}

impl Falsas {
    fn en(&self, r: &str) -> PathBuf {
        self.raiz.join(r.replace('/', "\\"))
    }
    fn quitar(&self, r: &str) {
        let p = self.en(r);
        let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    }
}

impl Acciones for Falsas {
    fn elevado(&self) -> bool {
        self.averia == Averia::Elevado
    }
    /// Se comporta como Spicetify 2.46.7 según su código.
    fn spicetify(&self, a: &[&str]) -> Result<i32, Aviso> {
        let mut v = self.visto.lock().unwrap();
        v.ordenes.push(a.join(" "));
        if self.averia == Averia::NoTermina {
            return Err(Aviso::new("spicetify_colgado"));
        }
        for orden in a.iter().filter(|o| **o != "-n") {
            match *orden {
                "restore" if self.averia == Averia::Todo => return Ok(1),
                "restore" => {
                    self.quitar("Spotify/Apps/xpui");
                    std::fs::write(self.en("Spotify/Apps/xpui.spa"), "").unwrap();
                    v.roto = false;
                }
                "backup" => {}
                "apply" if self.averia == Averia::Miente => {}
                "apply" if matches!(self.averia, Averia::Aplicar | Averia::Todo) => return Ok(1),
                "apply" => {
                    self.quitar("Spotify/Apps/xpui.spa");
                    std::fs::create_dir_all(self.en("Spotify/Apps/xpui")).unwrap();
                    std::fs::write(self.en("Spotify/Apps/xpui/spicetify-config.json"), "{}").unwrap();
                    v.roto = self.averia == Averia::SpotifyCae;
                }
                otra => panic!("orden inesperada: {otra}"),
            }
        }
        // Al acabar, reinicia Spotify salvo que se le pida que no.
        if !a.contains(&"-n") {
            v.abierto = !v.roto;
        }
        Ok(0)
    }
    fn version(&self) -> Option<String> {
        let v = std::fs::read_to_string(self.en("programa/spicetify.exe")).ok()?;
        Some(if self.averia == Averia::VersionRara && v == "2.46.7" { "9.9.9".into() } else { v })
    }
    fn abrir_spotify(&self) {
        let mut v = self.visto.lock().unwrap();
        v.ordenes.push("abrir".into());
        v.abierto = self.averia != Averia::NoAbre && !v.roto;
        if v.abierto && self.averia != Averia::SinVersion {
            std::fs::write(self.en("Spotify/prefs"), format!("app.last-launched-version=\"{NUEVA}\"\n")).unwrap();
        }
    }
    fn spotify_abierto(&self) -> bool {
        self.visto.lock().unwrap().abierto
    }
    fn publicada(&self, version: &str) -> Result<Publicada, Aviso> {
        interpretar(publicacion(version, "1.3.9").as_bytes()).ok_or_else(|| Aviso::new("x"))
    }
    fn bajar(&self, _: &str, destino: &Path, _: &Cancelacion, progreso: &dyn Fn(u64)) -> Result<(), Aviso> {
        if self.averia == Averia::SinRed {
            return Err(Aviso::con("sin_red", "x"));
        }
        progreso(3);
        std::fs::write(destino, if self.averia == Averia::HashMalo { "otra cosa" } else { "abc" }).map_err(|_| Aviso::new("x"))
    }
    fn extraer(&self, _: &Path, destino: &Path) -> bool {
        std::fs::create_dir_all(destino.join("jsHelper")).unwrap();
        std::fs::write(destino.join("jsHelper").join("a.js"), "nuevo").unwrap();
        if self.averia != Averia::PaqueteRaro {
            std::fs::write(destino.join("spicetify.exe"), "2.46.7").unwrap();
        }
        true
    }
}

/// WinGet de mentira: cambia Spotify, o falla.
struct Winget {
    raiz: PathBuf,
    falla: bool,
    versiones: Mutex<HashMap<String, String>>,
}

impl Instalador for Winget {
    fn descargar(&self, _: &Orden, _: &Cancelacion, _: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        Ok(vec![])
    }
    fn instalar(&self, o: &Orden, _: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        if o.id == SPOTIFY {
            if self.falla {
                return Err(Error::new(Clase::Definitivo, Aviso::new("hash_incorrecto")));
            }
            std::fs::write(self.raiz.join(r"Spotify\Apps\xpui.spa"), "").unwrap();
        }
        self.versiones.lock().unwrap().insert(o.id.clone(), o.hasta.clone().unwrap());
        Ok(Instalacion::default())
    }
    fn real(&self, o: &Orden) -> Real {
        Real::Version(self.versiones.lock().unwrap().get(&o.id).cloned().unwrap_or_else(|| o.desde.clone().unwrap()))
    }
}

struct Final {
    fines: Vec<Fin>,
    ordenes: Vec<String>,
}

impl Final {
    fn de(&self, n: usize) -> (Desenlace, Vec<&str>) {
        let f = &self.fines[n];
        (f.desenlace, f.motivo.iter().chain(&f.avisos).map(|a| a.codigo.as_str()).collect())
    }
}

fn orden(id: &str, desde: &str, hasta: &str) -> Orden {
    let (proveedor, paquete) = id.split_once(':').unwrap();
    Orden {
        id: id.into(),
        proveedor: proveedor.into(),
        paquete: paquete.into(),
        nombre: id.into(),
        desde: Some(desde.into()),
        hasta: Some(hasta.into()),
        clave_instalado: None,
        tipo: Tipo::Programa,
        ambito: Ambito::Usuario,
        instalador: None,
        depende_de: vec![],
    }
}

fn spotify() -> Orden {
    orden(SPOTIFY, VIEJA, NUEVA)
}
fn otra() -> Orden {
    orden("winget:X.Otra", "1.0", "1.1")
}
fn cli() -> Orden {
    orden("spicetify:cli", "2.46.5", "2.46.7")
}
fn reparar() -> Orden {
    orden("spicetify:personalizacion", VIEJA, NUEVA)
}

fn correr(e: &Equipo, averia: Averia, winget_falla: bool, ordenes: Vec<Orden>) -> Final {
    let visto = Arc::new(Mutex::new(Visto::default()));
    let raiz = e.ruta("");
    let receta = || Receta {
        rutas: e.rutas(),
        copias: e.ruta("copias"),
        temporal: e.ruta("temporal"),
        acciones: Box::new(Falsas { raiz: raiz.clone(), averia, visto: visto.clone() }),
        plazos: Plazos { abrir: Duration::from_millis(30), asentar: Duration::from_millis(2), pulso: Duration::from_millis(2) },
    };
    let winget = Winget { raiz: raiz.clone(), falla: winget_falla, versiones: Default::default() };
    let instaladores: HashMap<String, Arc<dyn Instalador>> = HashMap::from([
        ("winget".to_string(), Arc::new(ConSpicetify { dentro: Box::new(winget), receta: receta() }) as Arc<dyn Instalador>),
        ("spicetify".to_string(), Arc::new(receta())),
    ]);
    let ritmo = Ritmo { pausa: Duration::from_millis(1), ..Default::default() };
    let mut d = Datos::abrir(&e.ruta("datos")).unwrap();
    let r = Lote { ordenes, instaladores, ritmo, cancelar: Default::default() }.ejecutar(&mut d, &mut |_| {});
    let ordenes = std::mem::take(&mut visto.lock().unwrap().ordenes);
    Final { fines: r.into_iter().map(|a| a.fin.unwrap()).collect(), ordenes }
}

fn apps(e: &Equipo) -> Apariencia {
    estado(&e.ruta("Spotify/Apps")).unwrap()
}

fn copias(e: &Equipo) -> Vec<PathBuf> {
    std::fs::read_dir(e.ruta("copias")).into_iter().flatten().flatten().map(|x| x.path()).collect()
}

#[test]
fn actualiza_spotify_y_vuelve_a_personalizarlo() {
    let e = Equipo::new("exito");
    let f = correr(&e, Averia::Nada, false, vec![spotify(), otra()]);
    assert_eq!(f.de(0), (Desenlace::Hecha, vec![]));
    assert_eq!(f.de(1), (Desenlace::Hecha, vec![]));
    // Se abre una vez para que apunte su versión, y después se aplica.
    assert_eq!(f.ordenes, ["abrir", "backup apply"]);
    assert_eq!(apps(&e), Apariencia::Personalizado);
    let copia = copias(&e).remove(0);
    assert_eq!(std::fs::read_to_string(copia.join(r"Themes\mio\user.css")).unwrap(), "mi tema");
    assert!(copia.join("config-xpui.ini").is_file() && !copia.join("Backup").exists(), "solo lo del usuario");
}

#[test]
fn si_no_se_puede_personalizar_spotify_queda_como_el_original() {
    for averia in [Averia::Aplicar, Averia::Miente, Averia::SpotifyCae] {
        let e = Equipo::new(&format!("restaura-{averia:?}"));
        let f = correr(&e, averia, false, vec![spotify(), otra()]);
        assert_eq!(f.de(0), (Desenlace::Hecha, vec!["spicetify_restaurado"]), "{averia:?}");
        assert_eq!(f.ordenes.last().unwrap(), "restore", "{averia:?}");
        assert_eq!(apps(&e), Apariencia::Original, "{averia:?}");
        assert_eq!(copias(&e).len(), 1, "se conserva la copia");
        assert_eq!(f.de(1).0, Desenlace::Hecha, "la otra app no se entera");
    }
}

#[test]
fn si_tampoco_se_puede_restaurar_lo_dice_claro() {
    let e = Equipo::new("todo-mal");
    let f = correr(&e, Averia::Todo, false, vec![spotify(), otra()]);
    assert_eq!(f.de(0), (Desenlace::RequiereAtencion, vec!["spicetify_sin_restaurar"]));
    assert_eq!(f.de(1).0, Desenlace::Hecha);
    assert_eq!(std::fs::read_to_string(e.ruta("spicetify/Themes/mio/user.css")).unwrap(), "mi tema");
}

#[test]
fn si_spicetify_no_termina_no_se_le_pisa() {
    let e = Equipo::new("colgado");
    let f = correr(&e, Averia::NoTermina, false, vec![spotify()]);
    assert_eq!(f.de(0), (Desenlace::RequiereAtencion, vec!["spicetify_colgado"]));
    assert_eq!(f.ordenes, ["abrir", "backup apply"], "no se lanza otra orden a la vez");
}

#[test]
fn si_spotify_no_confirma_su_version_no_se_personaliza() {
    for (averia, motivo) in [(Averia::NoAbre, "spotify_no_arranca"), (Averia::SinVersion, "spotify_sin_version")] {
        let e = Equipo::new(&format!("version-{averia:?}"));
        let f = correr(&e, averia, false, vec![spotify(), otra()]);
        assert_eq!(f.de(0), (Desenlace::RequiereAtencion, vec![motivo]));
        assert_eq!(f.ordenes, ["abrir"]);
        assert_eq!(f.de(1).0, Desenlace::Hecha);
    }
}

#[test]
fn si_falla_la_instalacion_de_spotify_no_se_toca_la_personalizacion() {
    let e = Equipo::new("winget-falla");
    let f = correr(&e, Averia::Nada, true, vec![spotify(), otra()]);
    assert_eq!(f.de(0), (Desenlace::Fallida, vec!["hash_incorrecto"]));
    assert!(f.ordenes.is_empty());
    assert_eq!(apps(&e), Apariencia::Personalizado);
    assert_eq!(f.de(1).0, Desenlace::Hecha);
}

#[test]
fn lo_que_no_se_puede_hacer_bien_no_se_empieza() {
    let e = Equipo::new("elevado");
    let f = correr(&e, Averia::Elevado, false, vec![spotify(), reparar(), cli(), otra()]);
    for n in 0..3 {
        assert_eq!(f.de(n), (Desenlace::RequiereAtencion, vec!["spicetify_elevado"]));
    }
    assert_eq!(f.de(3).0, Desenlace::Hecha);
    assert!(f.ordenes.is_empty() && copias(&e).is_empty());
    e.escribir("spicetify/config-xpui.ini", "[Setting]\nspotify_path = D:\\Otro\\Spotify\n[Backup]\nversion = 1\nwith = 2.46.5\n");
    let f = correr(&e, Averia::Nada, false, vec![spotify()]);
    assert_eq!(f.de(0), (Desenlace::RequiereAtencion, vec!["spicetify_otra_carpeta"]));
    assert_eq!(apps(&e), Apariencia::Personalizado);
}

#[test]
fn sin_personalizacion_la_receta_no_interviene() {
    let e = Equipo::new("no-interviene");
    e.escribir("spicetify/config-xpui.ini", "[Backup]\nversion =\nwith =\n");
    let f = correr(&e, Averia::Nada, false, vec![spotify()]);
    assert_eq!(f.de(0), (Desenlace::Hecha, vec![]));
    assert!(f.ordenes.is_empty() && copias(&e).is_empty());
}

#[test]
fn repara_la_personalizacion() {
    let e = Equipo::new("repara");
    e.llega_otro_spotify();
    let f = correr(&e, Averia::Nada, false, vec![reparar()]);
    assert_eq!(f.de(0), (Desenlace::Hecha, vec![]));
    assert_eq!(apps(&e), Apariencia::Personalizado);
    // Otra vez: ya está puesta y no se repite.
    let f = correr(&e, Averia::Nada, false, vec![reparar()]);
    assert_eq!((f.de(0).0, f.ordenes.len()), (Desenlace::YaEstaba, 0));

    let e = Equipo::new("repara-mal");
    e.llega_otro_spotify();
    let f = correr(&e, Averia::Aplicar, false, vec![reparar()]);
    assert_eq!(f.de(0), (Desenlace::Fallida, vec!["spicetify_restaurado"]), "no se puede decir que está reparada");
    assert_eq!(apps(&e), Apariencia::Original);
}

#[test]
fn actualiza_spicetify_sin_abrir_spotify() {
    let e = Equipo::new("cli");
    e.escribir("programa/Themes/suyo.css", "del usuario");
    let f = correr(&e, Averia::Nada, false, vec![cli()]);
    assert_eq!(f.de(0), (Desenlace::Hecha, vec!["sin_firma"]));
    assert_eq!(f.ordenes, ["-n restore backup apply"]);
    let lee = |r: &str| std::fs::read_to_string(e.ruta(r)).unwrap();
    assert_eq!((lee("programa/spicetify.exe"), lee("programa/jsHelper/a.js"), lee("programa/Themes/suyo.css")), ("2.46.7".into(), "nuevo".into(), "del usuario".into()));
    assert!(!e.ruta("programa/.actualisalo-anterior").exists());
}

/// Spicetify nuevo que se niega a aplicar sin tocar nada: no se quita la personalización que había.
#[test]
fn si_spicetify_se_niega_sin_tocar_nada_spotify_sigue_igual() {
    let e = Equipo::new("cli-se-niega");
    let f = correr(&e, Averia::Todo, false, vec![cli()]);
    assert_eq!(f.de(0).0, Desenlace::Hecha, "Spicetify sí se ha actualizado");
    assert!(f.de(0).1.contains(&"spicetify_sin_cambios"), "{:?}", f.de(0));
    assert_eq!(f.ordenes, ["-n restore backup apply"], "no se restaura nada");
    assert_eq!(apps(&e), Apariencia::Personalizado);
}

#[test]
fn un_spicetify_dudoso_no_llega_a_usarse() {
    for (averia, motivo) in [(Averia::HashMalo, "hash_incorrecto"), (Averia::PaqueteRaro, "descarga_ilegible"), (Averia::VersionRara, "spicetify_sin_cambiar"), (Averia::SinRed, "sin_red")] {
        let e = Equipo::new(&format!("cli-{averia:?}"));
        let dependiente = Orden { depende_de: vec!["spicetify:cli".into()], ..spotify() };
        let f = correr(&e, averia, false, vec![cli(), dependiente, otra()]);
        assert_eq!(f.de(0), (Desenlace::Fallida, vec![motivo]), "{averia:?}");
        assert_eq!(f.de(1), (Desenlace::Omitida, vec!["dependencia_fallida"]), "Spotify no se actualiza sin él");
        assert_eq!(f.de(2).0, Desenlace::Hecha);
        assert_eq!(std::fs::read_to_string(e.ruta("programa/spicetify.exe")).unwrap(), "2.46.5", "{averia:?}");
        assert_eq!(std::fs::read_to_string(e.ruta("programa/jsHelper/a.js")).unwrap(), "viejo", "{averia:?}");
        assert!(f.ordenes.is_empty());
        assert_eq!(apps(&e), Apariencia::Personalizado);
    }
}

#[test]
fn guarda_solo_las_ultimas_copias() {
    let e = Equipo::new("copias");
    for n in 1..=5 {
        e.escribir(&format!("copias/spicetify-{n}/x"), "");
    }
    e.escribir("copias/otra-cosa/x", "");
    correr(&e, Averia::Nada, false, vec![spotify()]);
    let mut v: Vec<_> = copias(&e).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    v.sort();
    assert_eq!(v.len(), 4, "{v:?}");
    assert!(v.contains(&"otra-cosa".to_string()) && v.contains(&"spicetify-5".to_string()) && !v.contains(&"spicetify-3".to_string()));
}
