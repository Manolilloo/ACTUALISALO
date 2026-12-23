//! ACTUALISALO se actualiza a sí misma desde las versiones publicadas de su proyecto en GitHub.
//!
//! Baja cada archivo a una carpeta aparte, exige la huella SHA-256 que publica GitHub y solo entonces
//! cambia los de verdad: aparta los viejos, pone los nuevos y, si algo falla, deja todo como estaba.
//! Windows deja cambiar de nombre un programa en marcha, pero no borrarlo: lo apartado se borra al abrir.

use super::{auxiliar, previo};
use crate::modelo::Aviso;
use crate::proveedores::Cancelacion;
use crate::red;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, Owned};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

pub const PROYECTO: &str = "Manolilloo/ACTUALISALO";
const PROGRAMA: &str = "actualisalo.exe";
/// El programa va el último: si se corta a medias, sigue abriendo el viejo y se vuelve a intentar.
const PIEZAS: [&str; 3] = ["Microsoft.Management.Deployment.winmd", "actualisalo-auxiliar.exe", PROGRAMA];
/// Solo si ya está en la carpeta.
const OPCIONAL: &str = "actualisalo-cli.exe";
const TAMANO_MAXIMO: u64 = 64 << 20;
const PREPARADA: &str = ".nueva";
const APARTADO: &str = "viejo";
const NOVEDADES: &str = "novedades.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Pieza {
    pub nombre: String,
    /// Ruta en github.com.
    pub ruta: String,
    pub tamano: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Nueva {
    pub version: String,
    pub notas: String,
    pub piezas: Vec<Pieza>,
}

/// Lo que se cuenta al abrir por primera vez la versión nueva.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Novedades {
    pub version: String,
    pub notas: String,
}

/// De dónde salen las versiones. Fuera de las pruebas, siempre GitHub.
pub struct Fuente {
    pub pedir: Box<dyn Fn() -> Result<Vec<u8>, Aviso> + Send>,
    pub bajar: Box<dyn Fn(&Pieza, &Path, &dyn Fn() -> bool) -> Result<(), Aviso> + Send>,
}

impl Fuente {
    pub fn github() -> Self {
        #[cfg(feature = "propia-pruebas")]
        if let Some(d) = std::env::var_os("ACTUALISALO_PROPIA") {
            return Self::carpeta(d.into());
        }
        Self {
            pedir: Box::new(|| {
                red::pedir("api.github.com", 443, &format!("/repos/{PROYECTO}/releases/latest")).map_err(|a| match a.datos.first().map(String::as_str) {
                    Some("404") if a.codigo == "respuesta_http" => Aviso::new("propia_sin_publicar"),
                    _ => crate::proveedores::github::limite(a),
                })
            }),
            bajar: Box::new(|p, destino, cancelado| red::bajar("github.com", &p.ruta, destino, p.tamano, cancelado, &|_| {})),
        }
    }

    /// Una publicación de mentira: `latest.json` y los archivos al lado.
    pub fn carpeta(d: PathBuf) -> Self {
        let otra = d.clone();
        let mal = |_| Aviso::new("descarga_fallida");
        Self { pedir: Box::new(move || std::fs::read(d.join("latest.json")).map_err(mal)), bajar: Box::new(move |p, destino, _| std::fs::copy(otra.join(&p.nombre), destino).map(|_| ()).map_err(mal)) }
    }
}

fn numeros(v: &str) -> Option<[u32; 3]> {
    let p: Vec<&str> = v.split('.').collect();
    let n = |t: &str| (!t.is_empty() && t.len() <= 6 && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse().ok()).flatten();
    match p[..] {
        [a, b, c] => Some([n(a)?, n(b)?, n(c)?]),
        _ => None,
    }
}

/// `None`: ya se tiene la última. Solo acepta versiones definitivas, con todas sus piezas y su huella.
pub fn interpretar(json: &[u8], actual: &str) -> Result<Option<Nueva>, Aviso> {
    let rara = || Aviso::new("github_respuesta_rara");
    let j: serde_json::Value = serde_json::from_slice(json).map_err(|_| rara())?;
    if j["draft"] != false || j["prerelease"] != false {
        return Err(rara());
    }
    let etiqueta = j["tag_name"].as_str().ok_or_else(rara)?;
    let version = etiqueta.strip_prefix('v').unwrap_or(etiqueta);
    let (Some(publicada), Some(mia)) = (numeros(version), numeros(actual)) else { return Err(rara()) };
    // Nunca hacia atrás.
    if publicada <= mia {
        return Ok(None);
    }
    let archivos = j["assets"].as_array().ok_or_else(rara)?;
    let pieza = |nombre: &str| {
        let a = archivos.iter().find(|a| a["name"] == nombre)?;
        let ruta = format!("/{PROYECTO}/releases/download/{etiqueta}/{nombre}");
        let sha256 = a["digest"].as_str()?.strip_prefix("sha256:").filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let tamano = a["size"].as_u64().filter(|t| (1..=TAMANO_MAXIMO).contains(t))?;
        (a["browser_download_url"] == format!("https://github.com{ruta}")).then(|| Pieza { nombre: nombre.into(), ruta, tamano, sha256: sha256.into() })
    };
    let mut piezas = PIEZAS.iter().map(|n| pieza(n)).collect::<Option<Vec<_>>>().ok_or_else(|| Aviso::new("propia_incompleta"))?;
    piezas.splice(0..0, pieza(OPCIONAL));
    Ok(Some(Nueva { version: version.into(), notas: limpiar_notas(j["body"].as_str().unwrap_or_default()), piezas }))
}

/// Sin títulos ni marcas de formato, y corto: cabe en un aviso.
pub fn limpiar_notas(texto: &str) -> String {
    let lineas = texto.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let lineas = lineas.map(|l| l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).map_or(l.to_string(), |x| format!("• {x}")).replace("**", "").replace('`', ""));
    lineas.take(6).map(|l| l.chars().filter(|c| !c.is_control()).take(160).collect::<String>()).collect::<Vec<_>>().join("\n")
}

/// Dos ACTUALISALO no se cambian a la vez.
pub struct Turno(#[allow(dead_code)] Owned<HANDLE>);
// Nadie es dueño del objeto: solo se cierra, y eso vale desde cualquier hilo.
unsafe impl Send for Turno {}
impl Turno {
    fn tomar() -> Option<Self> {
        unsafe {
            let m = Owned::new(CreateMutexW(None, false, w!(r"Local\ACTUALISALO-propia")).ok()?);
            (GetLastError() != ERROR_ALREADY_EXISTS).then_some(Self(m))
        }
    }
}

/// Bajada y comprobada, a falta de ponerla. Si no se pone, se borra.
pub struct Lista {
    pub version: String,
    notas: String,
    carpeta: PathBuf,
    nombres: Vec<String>,
    _turno: Turno,
}

impl Drop for Lista {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.carpeta.join(PREPARADA));
    }
}

/// Carpeta del programa en marcha.
pub fn carpeta() -> Result<PathBuf, Aviso> {
    std::env::current_exe().ok().filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(PROGRAMA))).and_then(|p| Some(p.parent()?.to_path_buf())).ok_or_else(|| Aviso::new("propia_sin_escritura"))
}

/// Mira si hay una versión nueva y la deja lista. No cambia nada de lo que se está usando.
pub fn preparar(f: &Fuente, actual: &str, carpeta: &Path, cancelar: &Cancelacion) -> Result<Option<Lista>, Aviso> {
    let turno = Turno::tomar().ok_or_else(|| Aviso::new("propia_otra_abierta"))?;
    limpiar(carpeta);
    let Some(n) = interpretar(&(f.pedir)()?, actual)? else { return Ok(None) };
    let preparada = carpeta.join(PREPARADA);
    // En Archivos de programa no se puede escribir sin permiso: mejor saberlo antes de bajar nada.
    std::fs::create_dir(&preparada).map_err(|_| Aviso::new("propia_sin_escritura"))?;
    let mut lista = Lista { version: n.version, notas: n.notas, carpeta: carpeta.into(), nombres: vec![], _turno: turno };
    let cancelado = || cancelar.cancelado();
    for p in n.piezas.iter().filter(|p| p.nombre != OPCIONAL || carpeta.join(OPCIONAL).is_file()) {
        let destino = preparada.join(&p.nombre);
        (f.bajar)(p, &destino, &cancelado)?;
        if std::fs::metadata(&destino).map(|m| m.len()).ok() != Some(p.tamano) {
            return Err(Aviso::new("descarga_fallida"));
        }
        instalar::confianza::exigir(&destino, &p.sha256).map_err(|x| super::Error::from(x).aviso)?;
        lista.nombres.push(p.nombre.clone());
    }
    Ok(Some(lista))
}

/// ¿Se puede bajar sin preguntar? Con datos móviles, no.
pub fn conviene() -> bool {
    !previo::red_de_pago() && previo::hay_internet()
}

/// Cambia los archivos. Lo que esté en marcha sigue con los viejos hasta que se cierre.
pub fn poner(l: Lista, datos: &Path) -> Result<PathBuf, Aviso> {
    if auxiliar::trabajando() {
        return Err(Aviso::new("auxiliar_ocupado"));
    }
    let programa = l.carpeta.join(PROGRAMA);
    // El proceso que lee los iconos es este mismo programa y dura muy poco.
    let fin = Instant::now() + Duration::from_millis(1500);
    while previo::otro_abierto(&programa) {
        if Instant::now() > fin {
            return Err(Aviso::new("propia_otra_abierta"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    cambiar(&l.carpeta, &l.nombres).map_err(|_| Aviso::new("propia_no_cambiada"))?;
    let n = Novedades { version: l.version.clone(), notas: l.notas.clone() };
    let _ = serde_json::to_vec(&n).map(|b| std::fs::write(datos.join(NOVEDADES), b));
    Ok(programa)
}

/// Todas o ninguna.
fn cambiar(carpeta: &Path, nombres: &[String]) -> std::io::Result<()> {
    let marca = std::process::id();
    let mut hechas: Vec<(PathBuf, Option<PathBuf>)> = vec![];
    let r = nombres.iter().try_for_each(|n| {
        let (destino, vieja) = (carpeta.join(n), carpeta.join(format!("{n}.{marca}.{APARTADO}")));
        let habia = destino.is_file();
        if habia {
            std::fs::rename(&destino, &vieja)?;
        }
        hechas.push((destino.clone(), habia.then_some(vieja)));
        std::fs::rename(carpeta.join(PREPARADA).join(n), &destino)
    });
    if r.is_err() {
        for (destino, vieja) in hechas.iter().rev() {
            let _ = std::fs::remove_file(destino);
            if let Some(v) = vieja {
                let _ = std::fs::rename(v, destino);
            }
        }
    }
    r
}

/// Borra lo que dejó la versión anterior. Lo que siga en uso se borrará otro día.
fn limpiar(carpeta: &Path) {
    let _ = std::fs::remove_dir_all(carpeta.join(PREPARADA));
    for e in std::fs::read_dir(carpeta).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let nuestra = PIEZAS.iter().chain([&OPCIONAL]).any(|p| n.strip_prefix(p).and_then(|r| r.strip_prefix('.')).and_then(|r| r.strip_suffix(APARTADO)).is_some_and(|r| r.strip_suffix('.').is_some_and(|m| !m.is_empty() && m.bytes().all(|b| b.is_ascii_digit()))));
        if nuestra {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Lo nuevo de esta versión, una sola vez.
pub fn novedades(datos: &Path, actual: &str) -> Option<Novedades> {
    let archivo = datos.join(NOVEDADES);
    let n = std::fs::read(&archivo).ok()?;
    let _ = std::fs::remove_file(&archivo);
    serde_json::from_slice::<Novedades>(&n).ok().filter(|n| n.version == actual)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn carpeta(nombre: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("actualisalo-propia-{}-{nombre}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(PREPARADA)).unwrap();
        d
    }

    #[test]
    fn cambia_todas_o_ninguna() {
        let nombres: Vec<String> = PIEZAS.map(String::from).into();
        let leer = |d: &Path| PIEZAS.map(|n| std::fs::read_to_string(d.join(n)).unwrap_or_default());
        let d = carpeta("bien");
        for n in PIEZAS {
            std::fs::write(d.join(n), "vieja").unwrap();
            std::fs::write(d.join(PREPARADA).join(n), "nueva").unwrap();
        }
        cambiar(&d, &nombres).unwrap();
        assert_eq!(leer(&d), ["nueva"; 3]);
        std::fs::write(d.join("actualisalo.exe.mio.viejo"), "del usuario").unwrap();
        limpiar(&d);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 4, "quedan las tres piezas y lo que no es nuestro");

        // Falta la última: todo vuelve a su sitio.
        std::fs::create_dir(d.join(PREPARADA)).unwrap();
        for n in &PIEZAS[..2] {
            std::fs::write(d.join(PREPARADA).join(n), "otra").unwrap();
        }
        assert!(cambiar(&d, &nombres).is_err());
        assert_eq!(leer(&d), ["nueva"; 3]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
