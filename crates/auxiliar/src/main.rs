//! Proceso con permisos de administrador. Lo abre ACTUALISALO mediante UAC, atiende un lote y termina.
//!
//! Solo entiende las operaciones de `instalar::protocolo`. No se fía de quien lo llama: valida cada
//! dato, vuelve a buscar cada cosa en su fuente oficial y comprueba los archivos por su cuenta.
#![windows_subsystem = "windows"]

mod canal;
mod carpeta;
mod restauracion;
mod windows_update;

use canal::Salida;
use instalar::protocolo::*;
use instalar::winget::Winget;
use instalar::{Clase, Fallo, Hecho};
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, TryLockError};

const DESCARGAS: usize = 3;

struct Estado {
    winget: Result<Winget, Fallo>,
    windows: windows_update::WindowsUpdate,
    carpeta: carpeta::Protegida,
    salida: Salida,
    cancelar: AtomicBool,
    /// Una instalación cada vez, aunque quien llama pidiera dos.
    instalando: Mutex<()>,
    bajando: (Mutex<usize>, Condvar),
    /// Paquetes descargados y comprobados en esta sesión.
    comprobados: Mutex<HashSet<(String, String)>>,
    /// Instaladores de GitHub bajados y comprobados en esta sesión, en la carpeta protegida.
    de_github: Mutex<HashMap<instalar::github::Proyecto, instalar::github::Bajado>>,
}

fn main() -> ExitCode {
    unsafe {
        use windows::Win32::System::LibraryLoader::*;
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((canal, padre)) = leer_argumentos(&args) else { return 2.into() };
    match atender(canal, padre) {
        Ok(()) => 0.into(),
        Err(codigo) => codigo.into(),
    }
}

/// `--canal <32 cifras hexadecimales> --padre <proceso>`, y nada más.
fn leer_argumentos(a: &[String]) -> Option<(&str, u32)> {
    match a {
        [x, canal, y, padre] if x == "--canal" && y == "--padre" => {
            let bien = canal.len() == 32 && canal.bytes().all(|b| b.is_ascii_hexdigit());
            Some((canal.as_str(), padre.parse().ok().filter(|_| bien)?))
        }
        _ => None,
    }
}

fn atender(canal: &str, padre: u32) -> Result<(), u8> {
    let _unico = canal::Unico::tomar().ok_or(3)?;
    let (mut entrada, salida) = canal::conectar(canal, padre).ok_or(4)?;
    let carpeta = carpeta::Protegida::crear().ok_or(5)?;
    let estado = Arc::new(Estado {
        winget: match canal::mismo_usuario(padre) {
            true => Winget::instalado(carpeta.ruta().to_path_buf()),
            // WinGet trabaja con las apps de cada cuenta: con otra vería las suyas, no las del usuario.
            false => Err(Fallo::new(Clase::Definitivo, "otra_cuenta")),
        },
        windows: Default::default(),
        carpeta,
        salida,
        cancelar: AtomicBool::new(false),
        instalando: Mutex::new(()),
        bajando: (Mutex::new(0), Condvar::new()),
        comprobados: Default::default(),
        de_github: Default::default(),
    });
    let mut hilos = vec![];
    // Sale al pedirlo, al cerrarse el canal o ante el primer mensaje que no entiende.
    while let Ok(Some(linea)) = leer_linea(&mut entrada) {
        let Some(p) = leer_peticion(&linea) else { break };
        match p.hacer {
            Operacion::Terminar {} => break,
            Operacion::CancelarDescargas {} => {
                estado.cancelar.store(true, SeqCst);
                estado.responder(p.n, Ok(Hecho::default()));
            }
            hacer => {
                let e = estado.clone();
                hilos.push(std::thread::spawn(move || {
                    let r = catch_unwind(AssertUnwindSafe(|| e.hacer(p.n, &hacer))).unwrap_or_else(|_| Err(Fallo::new(Clase::Incierto, "fallo_interno")));
                    e.responder(p.n, r);
                }));
            }
        }
    }
    // Si ACTUALISALO se ha cerrado, lo que se esté instalando termina; lo demás se deja.
    estado.cancelar.store(true, SeqCst);
    for h in hilos {
        let _ = h.join();
    }
    Ok(())
}

impl Estado {
    fn responder(&self, n: u32, r: Result<Hecho, Fallo>) {
        self.salida.enviar(&Mensaje { n, contenido: r.map_or_else(Contenido::Mal, Contenido::Bien) });
    }

    fn hacer(&self, n: u32, que: &Operacion) -> Result<Hecho, Fallo> {
        let avance = |p| self.salida.enviar(&Mensaje { n, contenido: Contenido::Progreso(p) });
        let cancelado = || self.cancelar.load(SeqCst);
        match que {
            Operacion::WingetDescargar(p) => {
                let w = self.winget.as_ref().map_err(Clone::clone)?;
                let _hueco = self.esperar_hueco()?;
                let firmado = w.descargar(p, &self.carpeta.ruta().join(format!("baja-{n}")), &cancelado)?;
                self.comprobados.lock().unwrap().insert((p.id.clone(), p.version.clone()));
                Ok(Hecho { avisos: if firmado { vec![] } else { vec!["sin_firma".into()] }, ..Default::default() })
            }
            Operacion::WindowsDescargar(a) => self.windows.descargar(&a.id, &avance, &cancelado).map(|_| Hecho::default()),
            Operacion::WingetInstalar(p) => self.en_exclusiva(|| {
                if !self.comprobados.lock().unwrap().contains(&(p.id.clone(), p.version.clone())) {
                    return Err(Fallo::new(Clase::Definitivo, "sin_descarga"));
                }
                self.winget.as_ref().map_err(Clone::clone)?.instalar(p)
            }),
            Operacion::WindowsInstalar(a) => self.en_exclusiva(|| self.windows.instalar(&a.id, &avance)),
            Operacion::GithubDescargar(p) => {
                let _hueco = self.esperar_hueco()?;
                let b = instalar::github::descargar(p, &self.carpeta.ruta().join(format!("github-{n}")), &cancelado)?;
                let avisos = if b.firmado { vec![] } else { vec!["github_sin_firma".into()] };
                self.de_github.lock().unwrap().insert(p.clone(), b);
                Ok(Hecho { avisos, ..Default::default() })
            }
            Operacion::GithubInstalar(p) => self.en_exclusiva(|| {
                let b = self.de_github.lock().unwrap().get(p).cloned().ok_or_else(|| Fallo::new(Clase::Definitivo, "sin_descarga"))?;
                instalar::github::instalar(&b)
            }),
            Operacion::PuntoDeRestauracion {} => self.en_exclusiva(restauracion::crear),
            Operacion::CancelarDescargas {} | Operacion::Terminar {} => Ok(Hecho::default()),
        }
    }

    fn en_exclusiva(&self, f: impl FnOnce() -> Result<Hecho, Fallo>) -> Result<Hecho, Fallo> {
        let _turno = match self.instalando.try_lock() {
            Ok(t) => t,
            // Un fallo anterior no impide seguir con lo demás.
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(Fallo::new(Clase::Ocupado, "otra_instalacion")),
        };
        // Si se cerró el canal antes de empezar, no se empieza.
        if self.salida.rota() {
            return Err(Fallo::new(Clase::Cancelado, "cancelado"));
        }
        f()
    }

    fn esperar_hueco(&self) -> Result<Hueco<'_>, Fallo> {
        let mut n = self.bajando.0.lock().unwrap();
        while *n >= DESCARGAS {
            n = self.bajando.1.wait(n).unwrap();
        }
        if self.cancelar.load(SeqCst) {
            return Err(Fallo::new(Clase::Cancelado, "cancelado"));
        }
        *n += 1;
        Ok(Hueco(self))
    }
}

struct Hueco<'a>(&'a Estado);
impl Drop for Hueco<'_> {
    fn drop(&mut self) {
        *self.0.bajando.0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0.bajando.1.notify_one();
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn argumentos_cerrados() {
        let a = |t: &str| t.split(' ').map(String::from).collect::<Vec<_>>();
        let c = "0123456789abcdef0123456789abcdef";
        assert_eq!(leer_argumentos(&a(&format!("--canal {c} --padre 12"))), Some((c, 12)));
        for malo in ["".into(), format!("--canal {c}"), format!("--canal {c} --padre x"), "--canal corto --padre 1".into(), format!("--canal {}g --padre 1", &c[1..]), format!("--canal {c} --padre 1 --extra"), format!("--padre 1 --canal {c}")] {
            assert_eq!(leer_argumentos(&a(&malo)), None, "{malo}");
        }
    }
}
