//! El recorrido completo: preparar, pedir permiso una vez, instalar y dejarlo apuntado.

use super::auxiliar::{self, Auxiliar};
use super::ejecutor::{Avance, Lote, Ritmo};
use super::previo::Abierta;
use super::spicetify::{ConSpicetify, Receta};
use super::*;
use crate::datos::Datos;
use std::collections::HashMap;
use std::sync::Arc;
use windows::core::{w, Owned};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

/// Lo que se espera a que las apps se cierren solas.
const ESPERA_CIERRE: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Clone, Debug, Default)]
pub struct Pedido {
    pub elegidas: Vec<String>,
    /// Saltos de rama y dudosas aceptados uno a uno.
    pub saltos: Vec<String>,
    /// Aceptar drivers aunque no se pueda crear un punto de restauración.
    pub sin_punto: bool,
    /// Apps abiertas que el usuario prefiere dejar para otro día.
    pub omitir: Vec<String>,
    /// Apps abiertas que el usuario acepta actualizar así, aunque su instalador las cierre.
    pub aunque_abiertas: Vec<String>,
    /// Apps abiertas que el usuario acepta que se cierren. Se les pide; no se fuerzan.
    pub cerrar: Vec<String>,
}

/// Lo que se le enseña al usuario antes de empezar. Prepararlo no cambia nada.
#[derive(Serialize, Clone, Debug)]
pub struct Preparado {
    pub ordenes: Vec<Orden>,
    pub rechazadas: Vec<(String, Aviso)>,
    pub abiertas: Vec<Abierta>,
    pub avisos: Vec<Aviso>,
    pub pide_permiso: bool,
    #[serde(skip)]
    sin_punto: bool,
    #[serde(skip)]
    aunque_abiertas: Vec<String>,
    #[serde(skip)]
    cerrar: Vec<String>,
}

pub fn preparar(r: &Resultado, inventario: &[Instalado], p: &Pedido) -> Preparado {
    let plan = plan::planificar(&r.filas, inventario, &p.elegidas, &p.saltos);
    let (omitidas, mut ordenes): (Vec<_>, Vec<_>) = plan.ordenes.into_iter().partition(|o| p.omitir.contains(&o.id));
    let mut rechazadas = plan.rechazadas;
    rechazadas.extend(omitidas.into_iter().map(|o| (o.id, Aviso::new("app_abierta"))));
    rechazadas.extend(plan::quitar_sueltas(&mut ordenes));
    plan::spicetify_antes(&mut ordenes);
    Preparado {
        abiertas: previo::abiertas(&ordenes),
        avisos: previo::avisos(),
        pide_permiso: ordenes.iter().any(con_permiso),
        sin_punto: p.sin_punto,
        aunque_abiertas: p.aunque_abiertas.clone(),
        cerrar: p.cerrar.clone(),
        ordenes,
        rechazadas,
    }
}

fn de_windows(o: &Orden) -> bool {
    matches!(o.tipo, Tipo::Sistema | Tipo::Driver)
}

fn con_permiso(o: &Orden) -> bool {
    de_windows(o) || (matches!(o.proveedor.as_str(), "winget" | "github") && o.ambito == Ambito::Equipo)
}

impl Preparado {
    pub fn ejecutar(self, datos: &mut Datos, cancelar: Cancelacion, emitir: &mut dyn FnMut(&[Avance])) -> Result<Vec<Avance>, Aviso> {
        let _turno = Turno::tomar().ok_or_else(|| Aviso::new("otra_actualisalo"))?;
        // Una ACTUALISALO anterior pudo cerrarse con algo instalándose.
        if auxiliar::trabajando() {
            return Err(Aviso::new("auxiliar_ocupado"));
        }
        let permiso = match self.pide_permiso {
            true => Auxiliar::abrir().map(Arc::new),
            false => Err(Aviso::new("sin_permiso")),
        };
        // Con el permiso ya resuelto: lo que no se vaya a instalar no se cierra.
        let por_cerrar: Vec<Orden> = self.ordenes.iter().filter(|o| self.cerrar.contains(&o.id) && (permiso.is_ok() || !con_permiso(o))).cloned().collect();
        if !por_cerrar.is_empty() && !cancelar.cancelado() {
            previo::pedir_cierre(&por_cerrar, ESPERA_CIERRE, &|| cancelar.cancelado());
        }
        let sin_punto = match &permiso {
            Ok(a) if self.ordenes.iter().any(de_windows) => {
                a.pedir(instalar::protocolo::Operacion::PuntoDeRestauracion {}, &|_| {}, &|| false).err().map(|f| Error::from(f).aviso)
            }
            _ => None,
        };
        let temporal = std::env::temp_dir().join(format!("ACTUALISALO-{}", std::process::id()));
        let winget = fuentes::Winget { auxiliar: permiso.clone(), temporal: temporal.clone(), clases: Default::default() };
        let copias = datos.carpeta().join("copias");
        let receta = || Receta::del_equipo(copias.clone(), temporal.clone());
        let winget = ConSpicetify { dentro: Box::new(winget), receta: receta() };
        let github = github::Github::new(permiso.clone(), temporal.clone());
        let windows = fuentes::Windows { auxiliar: permiso, sin_punto: sin_punto.filter(|_| !self.sin_punto) };
        let instaladores: HashMap<String, Arc<dyn Instalador>> =
            [("winget", Box::new(winget) as Box<dyn Instalador>), ("store", Box::new(fuentes::Store::default())), ("windows-update", Box::new(windows)), (crate::spicetify::ID, Box::new(receta())), (crate::flutter::ID, Box::new(flutter::Flutter::del_equipo(temporal.clone()))), ("github", Box::new(github))]
                .into_iter()
                .map(|(id, dentro)| (id.to_string(), Arc::new(SinCerrar { dentro, aceptadas: self.aunque_abiertas.clone(), cerrar: self.cerrar.clone() }) as Arc<dyn Instalador>))
                .collect();
        let r = Lote { ordenes: self.ordenes, instaladores, ritmo: Ritmo::default(), cancelar }.ejecutar(datos, emitir);
        let _ = std::fs::remove_dir_all(temporal);
        Ok(r)
    }
}

/// Vuelve a mirar, justo antes de instalar, si la app se ha abierto mientras tanto.
struct SinCerrar {
    dentro: Box<dyn Instalador>,
    aceptadas: Vec<String>,
    /// Se les ha pedido que se cierren: vale que quede algo de fondo, pero no una ventana.
    cerrar: Vec<String>,
}

impl Instalador for SinCerrar {
    fn descargar(&self, o: &Orden, cancelar: &Cancelacion, progreso: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        self.dentro.descargar(o, cancelar, progreso)
    }
    fn instalar(&self, o: &Orden, progreso: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        let vale = self.aceptadas.contains(&o.id) || self.cerrar.contains(&o.id) && !previo::a_la_vista(o);
        if !vale {
            if let Some(a) = previo::abiertas(std::slice::from_ref(o)).first() {
                return Err(Error::new(Clase::Atencion, Aviso::con("app_en_uso_ahora", a.procesos.join(", "))));
            }
        }
        self.dentro.instalar(o, progreso)
    }
    fn real(&self, o: &Orden) -> Real {
        self.dentro.real(o)
    }
}

/// Dos ACTUALISALO del mismo usuario no instalan a la vez.
struct Turno(#[allow(dead_code)] Owned<HANDLE>);
impl Turno {
    fn tomar() -> Option<Self> {
        unsafe {
            let m = Owned::new(CreateMutexW(None, false, w!(r"Local\ACTUALISALO-lote")).ok()?);
            (GetLastError() != ERROR_ALREADY_EXISTS).then_some(Self(m))
        }
    }
}

/// Para mirar el equipo sin instalar nada: tras un corte o un reinicio.
pub fn mirar(o: &Orden) -> Real {
    let sin = Err(Aviso::new("sin_permiso"));
    match o.proveedor.as_str() {
        "winget" => fuentes::Winget { auxiliar: sin, temporal: Default::default(), clases: Default::default() }.real(o),
        "store" => fuentes::Store::default().real(o),
        "windows-update" => fuentes::Windows { auxiliar: sin, sin_punto: None }.real(o),
        crate::flutter::ID => flutter::Flutter::del_equipo(Default::default()).real(o),
        "github" => github::real(o),
        crate::spicetify::ID => Receta::del_equipo(Default::default(), Default::default()).real(o),
        _ => Real::Desconocido,
    }
}

/// Al abrir: ¿quedó algo a medias o esperando un reinicio? Consulta rápida, sin mirar el equipo.
pub fn hay_pendiente(d: &Datos) -> bool {
    let arranque = previo::arranque();
    let espera = |p: &diario::Registro| p.momento < arranque && p.fin.as_ref().is_some_and(|f| f.desenlace == Desenlace::PendienteDeReiniciar);
    d.lote_interrumpido().ok().flatten().is_some() || d.historial(20).is_ok_and(|h| h.iter().flat_map(|l| &l.pasos).any(espera))
}

/// Aclara lo anterior mirando el equipo. Devuelve lo que se puede ofrecer para continuar.
pub fn ponerse_al_dia(d: &Datos) -> Result<Vec<Orden>, Aviso> {
    let _turno = Turno::tomar().ok_or_else(|| Aviso::new("otra_actualisalo"))?;
    // Lo que se instala sin permisos lo hace WinGet, que sigue aunque ACTUALISALO se cierre.
    if d.lote_interrumpido().ok().flatten().is_some() && (auxiliar::trabajando() || previo::winget_abierto()) {
        return Err(Aviso::new("auxiliar_ocupado"));
    }
    let mal = |_| Aviso::new("diario_no_escribe");
    d.revisar_reinicios(previo::arranque(), &mirar).map_err(mal)?;
    d.recuperar(&mirar).map_err(mal)
}

/// Solo tras pedirlo el usuario. Sin forzar: una app con trabajo sin guardar puede impedirlo.
pub fn reiniciar() -> Result<(), Aviso> {
    use std::os::windows::process::CommandExt;
    let mut b = [0u16; 260];
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut b)) } as usize;
    let orden = std::path::PathBuf::from(String::from_utf16_lossy(&b[..n.min(b.len())])).join("shutdown.exe");
    let r = std::process::Command::new(orden).args(["/r", "/t", "0"]).creation_flags(0x0800_0000).status();
    if r.is_ok_and(|s| s.success()) { Ok(()) } else { Err(Aviso::new("no_se_pudo_reiniciar")) }
}
