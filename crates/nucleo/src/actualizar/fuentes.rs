//! Cómo instala cada fuente.

use super::auxiliar::Auxiliar;
use super::*;
use crate::proveedores::{store, winget};
use crate::util::Com;
use instalar::protocolo::{Actualizacion, Operacion, Paquete};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;
use windows::core::{BSTR, HSTRING};
use windows::Management::Deployment::PackageManager;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::UpdateAgent::*;

/// El auxiliar, o por qué no lo hay.
pub type ConPermisos = Result<Arc<Auxiliar>, Aviso>;

pub(super) fn sin_permisos(a: &Aviso) -> Error {
    Error::new(if a.codigo == "uac_cancelado" { Clase::Cancelado } else { Clase::Definitivo }, a.clone())
}

pub(super) fn avisos(v: Vec<String>) -> Vec<Aviso> {
    v.iter().map(|c| Aviso::new(c)).collect()
}

/// Una descarga no cambia nada: si se pierde el auxiliar, simplemente ha fallado.
pub(super) fn de_descarga(f: instalar::Fallo) -> Error {
    let mut e = Error::from(f);
    if e.clase == Clase::Incierto {
        e.clase = Clase::Definitivo;
    }
    e
}

/// Lo instalado para todo el equipo va por el auxiliar; lo del usuario, sin elevar.
pub struct Winget {
    pub auxiliar: ConPermisos,
    /// Carpeta temporal para lo que se instala sin elevar.
    pub temporal: PathBuf,
    pub clases: winget::Clases,
}

impl Winget {
    fn local(&self) -> Result<instalar::winget::Winget, Error> {
        let _ = std::fs::create_dir_all(&self.temporal);
        Ok(instalar::winget::Winget::instalado(self.temporal.clone())?)
    }
}

fn paquete(o: &Orden) -> Result<Paquete, Error> {
    let instalador = o.instalador.clone().filter(|v| instalar::protocolo::INSTALADORES.contains(&v.as_str()));
    let p = Paquete {
        id: o.paquete.clone(),
        version: o.hasta.clone().unwrap_or_default(),
        instalador,
        // WinGet no dice la de lo instalado. Si eligiera otro archivo, lo baja y comprueba él.
        arquitectura: None,
    };
    if p.valido() {
        Ok(p)
    } else {
        Err(Error::new(Clase::Definitivo, Aviso::new("paquete_no_valido")))
    }
}

impl Instalador for Winget {
    fn descargar(&self, o: &Orden, cancelar: &Cancelacion, progreso: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        let p = paquete(o)?;
        let cancelado = || cancelar.cancelado();
        if o.ambito == Ambito::Equipo {
            let a = self.auxiliar.as_ref().map_err(sin_permisos)?;
            return a.pedir(Operacion::WingetDescargar(p), progreso, &cancelado).map(|h| avisos(h.avisos)).map_err(de_descarga);
        }
        let carpeta = self.temporal.join(format!("baja-{}", p.id));
        let firmado = self.local()?.descargar(&p, &carpeta, &cancelado)?;
        Ok(if firmado { vec![] } else { vec![Aviso::new("sin_firma")] })
    }

    fn instalar(&self, o: &Orden, progreso: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        if previo::msi_ocupado() {
            return Err(Error::new(Clase::Ocupado, Aviso::new("otra_instalacion")));
        }
        let p = paquete(o)?;
        let h = if o.ambito == Ambito::Equipo {
            self.auxiliar.as_ref().map_err(sin_permisos)?.pedir(Operacion::WingetInstalar(p), progreso, &|| false)?
        } else {
            self.local()?.instalar(&p)?
        };
        Ok(Instalacion { reinicio: h.reinicio, avisos: avisos(h.avisos), atencion: None })
    }

    fn real(&self, o: &Orden) -> Real {
        let _com = Com::iniciar();
        let codigo = o.clave_instalado.as_deref().and_then(|c| c.split_once(':')).map(|(_, c)| c);
        match winget::version_instalada(&self.clases, &o.paquete, codigo) {
            Ok(Some(v)) => Real::Version(v),
            _ => Real::Desconocido,
        }
    }
}

/// La Store por su herramienta oficial, sin elevar. Baja, comprueba e instala ella sola: solo se le
/// puede decir que empiece.
pub struct Store {
    pub ejecutable: PathBuf,
    /// Sin ninguna señal durante este tiempo se deja de esperar.
    pub paciencia: Duration,
}

impl Default for Store {
    fn default() -> Self {
        Self { ejecutable: store::ejecutable(), paciencia: Duration::from_secs(600) }
    }
}

impl Instalador for Store {
    fn descargar(&self, o: &Orden, _: &Cancelacion, _: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        match store::familia_valida(&o.paquete) {
            true => Ok(vec![]),
            false => Err(Error::new(Clase::Definitivo, Aviso::new("paquete_no_valido"))),
        }
    }

    fn instalar(&self, o: &Orden, progreso: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        self.descargar(o, &Cancelacion::default(), progreso)?;
        let mut hijo = Command::new(&self.ejecutable)
            .args(["update", &o.paquete, "--apply", "--format", "jsonl"])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Error::new(Clase::Definitivo, Aviso::con("store_no_arranca", e.raw_os_error().unwrap_or(0).to_string())))?;
        let tubo = hijo.stdout.take().expect("salida redirigida");
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut lector = std::io::BufReader::new(tubo);
            while let Ok(Some(l)) = instalar::protocolo::leer_linea(&mut lector) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        let mut lectura = Aplicada::default();
        loop {
            match rx.recv_timeout(self.paciencia) {
                Ok(l) => {
                    if let Some(p) = lectura.linea(&l) {
                        progreso(p);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    // Quien instala es un servicio de Windows: cerrar esto no lo deja a medias.
                    let _ = hijo.kill();
                    let _ = hijo.wait();
                    return Err(Error::new(Clase::Incierto, Aviso::new("store_parada")));
                }
            }
        }
        let codigo = hijo.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        lectura.resultado(codigo).map(|_| Instalacion::default()).map_err(|e| match super::previo::hay_internet() {
            // La Store da el mismo código para todo.
            false => Error::new(Clase::Temporal, Aviso::new("descarga_fallida")),
            true => e,
        })
    }

    /// La Store no dice qué versión ofrece, así que se mira si ha cambiado la que había.
    fn real(&self, o: &Orden) -> Real {
        let _com = Com::iniciar();
        let version = || -> windows::core::Result<Option<String>> {
            let mut mayor = None;
            for p in PackageManager::new()?.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(&o.paquete))? {
                let v = p.Id()?.Version()?;
                mayor = mayor.max(Some((v.Major, v.Minor, v.Build, v.Revision)));
            }
            Ok(mayor.map(|(a, b, c, d)| format!("{a}.{b}.{c}.{d}")))
        };
        match (version().ok().flatten(), &o.desde) {
            (Some(v), Some(desde)) if v == *desde => Real::SinAplicar,
            (Some(_), Some(_)) => Real::Aplicada,
            _ => Real::Desconocido,
        }
    }
}

/// Lo que va contando `store update --apply --format jsonl`. Solo se usan sus códigos, no sus frases.
#[derive(Default)]
pub struct Aplicada {
    operacion: Option<String>,
    error: Option<String>,
}

impl Aplicada {
    /// Devuelve el porcentaje, si la línea lo trae.
    pub fn linea(&mut self, l: &[u8]) -> Option<u8> {
        let v: serde_json::Value = serde_json::from_slice(l.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(l)).ok()?;
        let d = &v["data"];
        if let Some(h) = d["hresult"].as_i64().filter(|h| *h != 0) {
            self.error = Some(format!("0x{:08X}", h as u32));
        } else if let Some(h) = d["hresult"].as_str().or_else(|| d["code"].as_str()) {
            self.error = Some(h.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect());
        }
        if v["type"] == "completed" {
            self.operacion = d["operationStatus"].as_str().filter(|_| d["status"] == "succeeded").map(String::from);
        }
        d["percentComplete"].as_u64().map(|p| p.min(100) as u8)
    }

    pub fn resultado(self, codigo: i32) -> Result<(), Error> {
        match self.operacion.as_deref() {
            Some("Installed" | "AlreadyUpToDate") if codigo == 0 => Ok(()),
            _ => Err(Error::new(Clase::Definitivo, Aviso::con("store_fallo", self.error.unwrap_or_else(|| codigo.to_string())))),
        }
    }
}

/// Windows Update y drivers, siempre por el auxiliar.
pub struct Windows {
    pub auxiliar: ConPermisos,
    /// Por qué no se deben instalar drivers: no hay punto de restauración.
    pub sin_punto: Option<Aviso>,
}

fn actualizacion(o: &Orden) -> Actualizacion {
    Actualizacion { id: o.paquete.clone() }
}

/// Versión del driver que usa el dispositivo. Windows Update tarda en enterarse de lo recién instalado.
fn driver_en_uso(clave: &str) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY};
    let sub = clave.strip_prefix("driver:")?;
    crate::util::Clave::abrir(HKEY_LOCAL_MACHINE, &format!(r"SYSTEM\CurrentControlSet\Control\Class\{sub}"), KEY_WOW64_64KEY)?.texto("DriverVersion")
}

impl Instalador for Windows {
    fn descargar(&self, o: &Orden, cancelar: &Cancelacion, progreso: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        let a = self.auxiliar.as_ref().map_err(sin_permisos)?;
        if let (Some(motivo), Tipo::Driver) = (&self.sin_punto, o.tipo) {
            return Err(Error::new(Clase::Atencion, motivo.clone()));
        }
        a.pedir(Operacion::WindowsDescargar(actualizacion(o)), progreso, &|| cancelar.cancelado()).map_err(de_descarga)?;
        Ok(self.sin_punto.iter().cloned().collect())
    }

    fn instalar(&self, o: &Orden, progreso: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        let a = self.auxiliar.as_ref().map_err(sin_permisos)?;
        let h = a.pedir(Operacion::WindowsInstalar(actualizacion(o)), progreso, &|| false)?;
        Ok(Instalacion { reinicio: h.reinicio, ..Default::default() })
    }

    fn real(&self, o: &Orden) -> Real {
        if o.tipo == Tipo::Driver {
            return o.clave_instalado.as_deref().and_then(driver_en_uso).map_or(Real::Desconocido, Real::Version);
        }
        let _com = Com::iniciar();
        let mirar = || -> windows::core::Result<Real> {
            if !instalar::protocolo::guid_valido(&o.paquete) {
                return Ok(Real::Desconocido);
            }
            unsafe {
                let sesion: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER)?;
                let b = sesion.CreateUpdateSearcher()?;
                // Primero con lo que ya sabe este equipo. Lo recién instalado solo lo confirma el servidor.
                for en_linea in [false, true] {
                    b.SetOnline(en_linea.into())?;
                    for (instalada, real) in [(1, Real::Aplicada), (0, Real::SinAplicar)] {
                        let r = b.Search(&BSTR::from(format!("UpdateID='{}' and IsInstalled={instalada} and DeploymentAction=*", o.paquete)))?;
                        if r.Updates()?.Count()? > 0 {
                            return Ok(real);
                        }
                    }
                }
                Ok(Real::Desconocido)
            }
        };
        mirar().unwrap_or(Real::Desconocido)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn leer(lineas: &[&str], codigo: i32) -> (Vec<u8>, Result<(), Error>) {
        let mut a = Aplicada::default();
        (lineas.iter().filter_map(|l| a.linea(l.as_bytes())).collect(), a.resultado(codigo))
    }

    #[test]
    fn respuestas_reales_de_la_store() {
        let avance = r#"{"schemaVersion":1,"command":"update","type":"progress","data":{"productId":"9WZDNCRFJ3Q2","state":"Downloading","percentComplete":45,"bytesDownloaded":7007410,"downloadSizeInBytes":12136043,"hresult":null,"errorMessage":null}}"#;
        let fin = r#"{"schemaVersion":1,"command":"update","type":"completed","data":{"status":"succeeded","count":1,"partial":false,"operationStatus":"Installed"}}"#;
        assert_eq!(leer(&[avance, fin], 0), (vec![45], Ok(())));
        assert!(leer(&[avance, fin], 1).1.is_err());
        assert!(leer(&[avance], 0).1.is_err(), "sin final no hay éxito");
        assert!(leer(&[&fin.replace("Installed", "StoreUpdateAvailable")], 0).1.is_err());
        let error = r#"{"schemaVersion":1,"command":"update","type":"error","data":{"code":"command_failed","message":"Could not find installed product metadata."}}"#;
        let cortada = r#"{"schemaVersion":1,"command":"update","type":"completed","data":{"status":"failed","count":0,"partial":false}}"#;
        assert_eq!(leer(&[error, cortada], 1).1.unwrap_err().aviso, Aviso::con("store_fallo", "command_failed"));
    }
}
