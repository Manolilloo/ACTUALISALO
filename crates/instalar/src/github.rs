//! Actualizar lo que el usuario unió a mano con un proyecto de GitHub.
//!
//! No se fía de nadie: vuelve a preguntar a GitHub por la última versión, elige el instalador con
//! `eleccion`, lo baja del propio proyecto, exige la huella SHA-256 que publica GitHub y rechaza una
//! firma manipulada. Instala sin ventanas si reconoce el instalador (MSI, Inno Setup o NSIS); si no,
//! lo abre para que el usuario lo termine.

use crate::eleccion::{self, Archivo};
use crate::{confianza, Clase, Fallo, Hecho};
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

const SIN_VENTANA: u32 = 0x0800_0000;
/// Un instalador que espera al usuario puede tardar; pasado esto, no se sabe cómo ha quedado.
const PACIENCIA: Duration = Duration::from_secs(60 * 60);

/// Lo que pide ACTUALISALO. El auxiliar no se fía: lo vuelve a mirar todo en GitHub.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Proyecto {
    /// `autor/proyecto`.
    pub proyecto: String,
    /// La versión que vio la búsqueda.
    pub version: String,
    /// Lo instalado es un MSI.
    pub msi: bool,
}

impl Proyecto {
    pub fn valido(&self) -> bool {
        let parte = |p: &str| !p.is_empty() && p.len() <= 100 && !p.starts_with('.') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        let bien = self.proyecto.split_once('/').is_some_and(|(a, n)| parte(a) && parte(n));
        bien && !self.version.is_empty() && self.version.len() <= 64 && self.version.bytes().all(|b| b.is_ascii_graphic())
    }
}

/// Un instalador ya bajado y comprobado.
#[derive(Clone, Debug, PartialEq)]
pub struct Bajado {
    pub ruta: PathBuf,
    pub msi: bool,
    pub firmado: bool,
}

/// Pregunta otra vez a GitHub, elige el archivo, lo baja a `carpeta` y lo comprueba.
pub fn descargar(p: &Proyecto, carpeta: &Path, cancelado: &dyn Fn() -> bool) -> Result<Bajado, Fallo> {
    if !p.valido() {
        return Err(Fallo::new(Clase::Definitivo, "paquete_no_valido"));
    }
    let json = pedir("api.github.com", &format!("/repos/{}/releases/latest", p.proyecto), 4 << 20, cancelado).map_err(|f| {
        let tope = f.codigo == "respuesta_http" && f.datos.first().is_some_and(|c| c == "403" || c == "429");
        if tope { Fallo::new(Clase::Temporal, "github_limite") } else { f }
    })?;
    let j: serde_json::Value = serde_json::from_slice(&json).map_err(|_| Fallo::new(Clase::Temporal, "github_respuesta_rara"))?;
    if eleccion::version_publicada(&j).as_deref() != Some(p.version.as_str()) {
        return Err(Fallo::new(Clase::Definitivo, "github_version_cambiada"));
    }
    let a = eleccion::elegir(&j, &p.proyecto, Some(p.msi)).map_err(|c| Fallo::new(Clase::Definitivo, c))?;
    bajar_y_comprobar(&a, carpeta, cancelado)
}

pub fn bajar_y_comprobar(a: &Archivo, carpeta: &Path, cancelado: &dyn Fn() -> bool) -> Result<Bajado, Fallo> {
    let mal = |_| Fallo::new(Clase::Definitivo, "sin_carpeta");
    let _ = std::fs::remove_dir_all(carpeta);
    std::fs::create_dir_all(carpeta).map_err(mal)?;
    // El nombre lo pone ACTUALISALO: solo cambia la extensión, que decide cómo se instala.
    let ruta = carpeta.join(if a.msi { "instalador.msi" } else { "instalador.exe" });
    {
        let mut f = std::fs::File::create(&ruta).map_err(mal)?;
        recibir("github.com", &a.ruta, a.tamano, cancelado, &mut |b| f.write_all(b).map_err(mal))?;
    }
    if std::fs::metadata(&ruta).map(|m| m.len()).ok() != Some(a.tamano) {
        return Err(Fallo::new(Clase::Temporal, "descarga_fallida"));
    }
    let firmado = confianza::exigir(&ruta, &a.sha256)?;
    Ok(Bajado { ruta, msi: a.msi, firmado })
}

/// Cómo se instala sin preguntar. `None`: no se sabe y se abre con su ventana.
pub fn sin_preguntar(b: &Bajado) -> Option<Vec<String>> {
    if b.msi {
        return Some(["/i".into(), b.ruta.to_string_lossy().into_owned(), "/qn".into(), "/norestart".into()].into());
    }
    let mut inicio = vec![0u8; 8 << 20];
    let n = std::fs::File::open(&b.ruta).and_then(|mut f| std::io::Read::read(&mut f, &mut inicio)).unwrap_or(0);
    tipo_de_exe(&inicio[..n]).map(|t| t.iter().map(|x| x.to_string()).collect())
}

pub fn tipo_de_exe(bytes: &[u8]) -> Option<&'static [&'static str]> {
    let tiene = |s: &[u8]| bytes.windows(s.len()).any(|v| v == s);
    if tiene(b"Inno Setup") {
        Some(&["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
    } else if tiene(b"Nullsoft") {
        Some(&["/S"])
    } else {
        None
    }
}

/// Instala lo ya comprobado. Sin reiniciar nunca.
pub fn instalar(b: &Bajado) -> Result<Hecho, Fallo> {
    // Lo de la firma ya lo contó la descarga.
    let mut avisos = vec![];
    let mut orden = match (b.msi, sin_preguntar(b)) {
        (true, Some(a)) => {
            let mut c = Command::new(sistema("msiexec.exe"));
            c.args(a).creation_flags(SIN_VENTANA);
            c
        }
        (false, Some(a)) => {
            let mut c = Command::new(&b.ruta);
            c.args(a);
            c
        }
        (_, None) => {
            avisos.push("github_con_ventana".into());
            Command::new(&b.ruta)
        }
    };
    let carpeta = b.ruta.parent().unwrap_or(Path::new("."));
    let mut hijo = orden
        .current_dir(carpeta)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Fallo::con(Clase::Definitivo, "instalador_no_arranca", e.raw_os_error().unwrap_or(0).to_string()))?;
    let fin = Instant::now() + PACIENCIA;
    let codigo = loop {
        match hijo.try_wait() {
            Ok(Some(s)) => break s.code().unwrap_or(-1) as u32,
            Ok(None) if Instant::now() < fin => std::thread::sleep(Duration::from_millis(200)),
            // No se cierra: podría estar a medias.
            _ => return Err(Fallo::new(Clase::Incierto, "instalador_sin_terminar")),
        }
    };
    match codigo {
        0 => Ok(Hecho { reinicio: false, avisos }),
        3010 | 1641 => Ok(Hecho { reinicio: true, avisos }),
        1618 => Err(Fallo::new(Clase::Ocupado, "otra_instalacion")),
        1602 => Err(Fallo::new(Clase::Cancelado, "cancelado")),
        c => Err(Fallo::con(Clase::Definitivo, "github_instalador_fallo", c.to_string())),
    }
}

fn sistema(programa: &str) -> PathBuf {
    let mut b = [0u16; 260];
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut b)) } as usize;
    PathBuf::from(String::from_utf16_lossy(&b[..n.min(b.len())])).join(programa)
}

fn pedir(servidor: &str, ruta: &str, maximo: u64, cancelado: &dyn Fn() -> bool) -> Result<Vec<u8>, Fallo> {
    let mut v = vec![];
    recibir(servidor, ruta, maximo, cancelado, &mut |b| {
        v.extend_from_slice(b);
        Ok(())
    })?;
    Ok(v)
}

struct Asa(*mut c_void);
impl Asa {
    fn nueva(p: *mut c_void) -> Result<Self, Fallo> {
        if p.is_null() { Err(de_red(windows::core::Error::from_thread())) } else { Ok(Self(p)) }
    }
}
impl Drop for Asa {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn de_red(e: windows::core::Error) -> Fallo {
    Fallo::con(Clase::Temporal, "sin_red", format!("0x{:08X}", e.code().0))
}

/// GET por HTTPS con WinHTTP: el TLS y el proxy de Windows. Sigue las redirecciones de GitHub a su
/// almacén de archivos, siempre por HTTPS.
fn recibir(servidor: &str, ruta: &str, maximo: u64, cancelado: &dyn Fn() -> bool, trozo: &mut dyn FnMut(&[u8]) -> Result<(), Fallo>) -> Result<(), Fallo> {
    unsafe {
        let sesion = Asa::nueva(WinHttpOpen(w!("Mozilla/5.0"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(sesion.0, 10_000, 10_000, 10_000, 30_000).map_err(de_red)?;
        let conexion = Asa::nueva(WinHttpConnect(sesion.0, &HSTRING::from(servidor), 443, 0))?;
        let peticion = Asa::nueva(WinHttpOpenRequest(conexion.0, w!("GET"), &HSTRING::from(ruta), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(peticion.0, None, None, 0, 0, 0).map_err(de_red)?;
        WinHttpReceiveResponse(peticion.0, std::ptr::null_mut()).map_err(de_red)?;
        let (mut codigo, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(peticion.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut codigo as *mut _ as _), &mut n, std::ptr::null_mut())
            .map_err(de_red)?;
        if codigo != 200 {
            let clase = if codigo == 403 || codigo == 429 || codigo >= 500 { Clase::Temporal } else { Clase::Definitivo };
            return Err(Fallo::con(clase, "respuesta_http", codigo.to_string()));
        }
        let (mut bloque, mut total) = (vec![0u8; 64 << 10], 0u64);
        loop {
            if cancelado() {
                return Err(Fallo::new(Clase::Cancelado, "cancelado"));
            }
            let mut leidos = 0;
            WinHttpReadData(peticion.0, bloque.as_mut_ptr() as _, bloque.len() as u32, &mut leidos).map_err(de_red)?;
            if leidos == 0 {
                return Ok(());
            }
            total += u64::from(leidos);
            if total > maximo {
                return Err(Fallo::new(Clase::Definitivo, "respuesta_enorme"));
            }
            trozo(&bloque[..leidos as usize])?;
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn proyecto_cerrado() {
        let p = |proyecto: &str, version: &str| Proyecto { proyecto: proyecto.into(), version: version.into(), msi: false }.valido();
        assert!(p("SilyNoMeta/rtx-encore-hub", "2.7.0"));
        for (malo, v) in [("sin-barra", "1"), ("a/b/c", "1"), ("../x", "1"), ("a/.git", "1"), ("a b/c", "1"), ("a/b", ""), ("a/b", "1 2")] {
            assert!(!p(malo, v), "{malo} {v}");
        }
    }

    #[test]
    fn reconoce_inno_y_nsis() {
        assert_eq!(tipo_de_exe(b"MZ....Inno Setup Setup Data (6.2.0)...").map(|a| a[0]), Some("/VERYSILENT"));
        assert_eq!(tipo_de_exe(b"MZ....Nullsoft Install System v3.09"), Some(&["/S"][..]));
        assert_eq!(tipo_de_exe(b"MZ....cualquier otra cosa"), None);
    }

    #[test]
    fn huella_distinta_no_se_instala() {
        let carpeta = std::env::temp_dir().join(format!("actualisalo-prueba-github-{}", std::process::id()));
        std::fs::create_dir_all(&carpeta).unwrap();
        let ruta = carpeta.join("x.exe");
        std::fs::write(&ruta, b"no es lo que dice GitHub").unwrap();
        let r = confianza::exigir(&ruta, &"0".repeat(64));
        let _ = std::fs::remove_dir_all(&carpeta);
        assert_eq!(r.unwrap_err().codigo, "hash_incorrecto");
    }
}
