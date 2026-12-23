//! Windows Update y sus drivers por la API de Windows Update Agent, en una sola consulta: dos en
//! paralelo se esperan la una a la otra.

use super::*;
use crate::util::{texto_de_error, Clave, Com};
use windows::core::{Interface, BSTR};
use windows::Win32::Foundation::{DECIMAL, VARIANT_BOOL};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY};
use windows::Win32::System::UpdateAgent::*;

/// Sin `DeploymentAction=*` la API calla las opcionales: solo devuelve las de «Installation».
/// Comprobado el 16-12-2026 con KB5143899 (0 resultados sin él, 1 con él).
const CRITERIO: &str = "IsInstalled=0 and IsHidden=0 and DeploymentAction=*";

const SEGURIDAD: &str = "0fa1201d-4330-4fa8-8ae9-b877473b6441";
const CRITICAS: &str = "e6cf1350-c01b-414d-a61f-263d14d133b4";
const CAMBIO_DE_VERSION: &str = "3689bdc8-b205-4af4-8d4a-a63924c5e9d5";

pub struct WindowsUpdate;

impl Proveedor for WindowsUpdate {
    fn ficha(&self) -> Ficha {
        Ficha {
            id: "windows-update",
            nombre: "Windows Update y drivers",
            detecta: true,
            descarga: true,
            instala: true,
            elige_canal: false,
            abre_app: Some(Destino::WindowsUpdate),
            requiere_admin_para_buscar: false,
            limite: Duration::from_secs(90),
        }
    }

    fn le_corresponde(&self, i: &Instalado) -> bool {
        i.origen == Origen::Driver
    }

    fn consultar(&self, inventario: &[Instalado], cancelar: &Cancelacion) -> Result<Respuesta, Fallo> {
        let _com = Com::iniciar();
        let mut r = buscar(inventario, cancelar).map_err(|e| {
            // Como `es_de_red` de «instalar», que la búsqueda no puede usar.
            let red = matches!(e.code().0 as u32, 0x8007_2EE0..=0x8007_2F8F | 0x8024_4000..=0x8024_4FFF | 0x8024_0438);
            Aviso::con(if red { "wu_red" } else { "wu_error" }, texto_de_error(&e))
        })??;
        r.comprobados = inventario.iter().filter(|i| self.le_corresponde(i)).map(|i| i.clave.clone()).collect();
        if en_pausa() {
            r.avisos.push(Aviso::new("windows_en_pausa"));
            r.candidatos.iter_mut().for_each(|c| c.avisos.push(Aviso::new("windows_en_pausa")));
        }
        let politica = Clave::abrir(HKEY_LOCAL_MACHINE, r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate", KEY_WOW64_64KEY);
        if politica.is_some_and(|k| k.numero("ExcludeWUDriversInQualityUpdate") == Some(1)) {
            r.avisos.push(Aviso::new("drivers_excluidos"));
            // La política impide recibirlos: no se pueden dar por comprobados.
            r.comprobados.clear();
        }
        Ok(r)
    }
}

/// Windows exige que alguien escuche el final de la búsqueda.
#[windows::core::implement(ISearchCompletedCallback)]
struct AlTerminar(std::sync::mpsc::Sender<()>);

impl ISearchCompletedCallback_Impl for AlTerminar_Impl {
    fn Invoke(&self, _: windows::core::Ref<ISearchJob>, _: windows::core::Ref<ISearchCompletedCallbackArgs>) -> Interna<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

type Interna<T> = windows::core::Result<T>;

fn buscar(inventario: &[Instalado], cancelar: &Cancelacion) -> Interna<Result<Respuesta, Fallo>> {
    unsafe {
        let sesion: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER)?;
        let buscador = sesion.CreateUpdateSearcher()?;
        // Asíncrona para poder anularla de verdad.
        let (tx, rx) = std::sync::mpsc::channel();
        let aviso: ISearchCompletedCallback = AlTerminar(tx).into();
        let trabajo = buscador.BeginSearch(&BSTR::from(CRITERIO), &aviso, &Default::default())?;
        while rx.recv_timeout(Duration::from_millis(100)).is_err() && !trabajo.IsCompleted()?.as_bool() {
            if cancelar.cancelado() {
                trabajo.RequestAbort()?;
                return Ok(Err(Aviso::new("cancelado").into()));
            }
        }
        let res = buscador.EndSearch(&trabajo)?;
        let codigo = res.ResultCode()?;
        if codigo != orcSucceeded && codigo != orcSucceededWithErrors {
            return Ok(Err(Aviso::con("wu_resultado", codigo.0.to_string()).into()));
        }
        let mut r = Respuesta::default();
        if codigo == orcSucceededWithErrors {
            r.avisos.push(Aviso::new("wu_parcial"));
        }
        let lista = res.Updates()?;
        for i in 0..lista.Count()? {
            r.candidatos.push(candidato(&lista.get_Item(i)?, inventario)?);
        }
        Ok(Ok(r))
    }
}

fn si(v: Interna<VARIANT_BOOL>) -> Option<bool> {
    v.ok().map(|b| b.as_bool())
}

fn texto(b: Interna<BSTR>) -> Option<String> {
    b.ok().map(|b| String::from_utf16_lossy(&b)).filter(|s| !s.trim().is_empty())
}

unsafe fn candidato(u: &IUpdate, inventario: &[Instalado]) -> Interna<Candidato> {
    let nombre = texto(u.Title()).unwrap_or_default();
    let mut categorias = vec![];
    if let Ok(cs) = u.Categories() {
        for i in 0..cs.Count()? {
            categorias.extend(texto(cs.get_Item(i)?.CategoryID()).map(|s| s.to_lowercase()));
        }
    }
    let es = |id: &str| categorias.iter().any(|c| c == id);
    let opcional = si(u.cast::<IUpdate3>().and_then(|u| u.BrowseOnly())) == Some(true) || u.DeploymentAction().is_ok_and(|a| a == daOptionalInstallation);

    let mut c = Candidato {
        id: texto(u.Identity()?.UpdateID()).unwrap_or_default(),
        nombre,
        fabricante: None,
        clave_instalado: None,
        codigos: vec![],
        familias: vec![],
        version_instalada: None,
        version_disponible: None,
        ofrecida: true,
        decide_el_proveedor: true,
        tipo: Tipo::Sistema,
        categoria: clasificar(texto(u.MsrcSeverity()).as_deref(), es(SEGURIDAD), es(CRITICAS), opcional, si(u.IsBeta()) == Some(true)),
        salto_de_rama: es(CAMBIO_DE_VERSION),
        accion: Accion::Actualizar,
        ancla: None,
        avisos: vec![],
        detalle: Detalle {
            descripcion: texto(u.Description()),
            fecha: u.LastDeploymentChangeTime().ok().and_then(fecha_ole),
            // En las acumulativas el máximo es teórico (90 GB para una descarga normal): no dice nada.
            tamano: None,
            tamano_es_maximo: true,
            novedades_url: texto(u.SupportUrl()).map(|s| s.replacen("http://", "https://", 1)).filter(|s| crate::abrir::enlace_valido(s)),
            metodo: Some("windows_update".into()),
            compatible: Some(true),
            requiere_admin: Some(true),
            requiere_reinicio: None,
            requiere_cerrar: Some(false),
        },
    };
    if opcional {
        c.avisos.push(Aviso::new("opcional_de_windows"));
    }
    if let Ok(comportamiento) = u.InstallationBehavior() {
        c.detalle.requiere_reinicio = match comportamiento.RebootBehavior() {
            Ok(b) if b == irbNeverReboots => Some(false),
            Ok(b) if b == irbAlwaysRequiresReboot => Some(true),
            _ => None,
        };
        if si(comportamiento.CanRequestUserInput()) == Some(true) {
            c.avisos.push(Aviso::new("puede_pedir_datos"));
        }
    }
    if let Ok(d) = u.cast::<IWindowsDriverUpdate>() {
        c.tipo = if texto(d.DriverClass()).is_some_and(|x| x.eq_ignore_ascii_case("firmware")) { Tipo::Firmware } else { Tipo::Driver };
        c.fabricante = texto(d.DriverProvider());
        c.detalle.tamano = u.MaxDownloadSize().ok().and_then(entero).filter(|t| *t > 0);
        c.detalle.fecha = d.DriverVerDate().ok().and_then(fecha_ole).or(c.detalle.fecha);
        // La API no da la versión del driver; suele ir al final del título.
        c.version_disponible = version_del_titulo(&c.nombre);
        let hardware = texto(d.DriverHardwareID()).map(|h| h.to_lowercase());
        if let Some(i) = inventario.iter().find(|i| i.origen == Origen::Driver && hardware.is_some() && i.familia == hardware) {
            c.clave_instalado = Some(i.clave.clone());
            c.version_instalada = i.version.clone();
        }
        if c.tipo == Tipo::Firmware {
            // BIOS y UEFI no se instalan nunca desde aquí.
            c.accion = Accion::Ninguna;
            c.avisos.push(Aviso::new("firmware_no_se_instala"));
        }
    }
    Ok(c)
}

pub fn clasificar(gravedad: Option<&str>, seguridad: bool, critica: bool, opcional: bool, beta: bool) -> Categoria {
    match gravedad.map(str::to_lowercase).as_deref() {
        _ if beta => Categoria::Beta,
        Some("critical") => Categoria::SeguridadCritica,
        Some("important") => Categoria::Importante,
        _ if opcional => Categoria::Opcional,
        _ if seguridad || critica => Categoria::Importante,
        _ => Categoria::Recomendada,
    }
}

pub fn version_del_titulo(titulo: &str) -> Option<String> {
    let v = titulo.split_whitespace().last()?.trim_matches(['(', ')']);
    (v.contains('.') && v.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))).then(|| v.to_string())
}

/// Fecha OLE: días desde el 30-12-1899.
fn fecha_ole(d: f64) -> Option<i64> {
    (d > 36_526.0 && d < 80_000.0).then_some(((d - 25_569.0) * 86_400.0) as i64)
}

fn entero(d: DECIMAL) -> Option<u64> {
    unsafe {
        let escala = d.Anonymous1.Anonymous.scale;
        (d.Hi32 == 0 && escala <= 19).then(|| d.Anonymous2.Lo64 / 10u64.pow(escala.into()))
    }
}

/// Pausa puesta por el usuario en Configuración. Solo se lee.
fn en_pausa() -> bool {
    Clave::abrir(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\WindowsUpdate\UX\Settings", KEY_WOW64_64KEY)
        .and_then(|k| k.texto("PauseUpdatesExpiryTime"))
        .is_some_and(|f| pausa_vigente(&f, crate::util::ahora()))
}

/// `2026-03-25T19:55:02Z`. Se compara por días: el mismo día todavía cuenta como pausa.
pub fn pausa_vigente(hasta: &str, ahora: i64) -> bool {
    let n = |r: std::ops::Range<usize>| hasta.get(r).and_then(|s| s.parse::<u16>().ok());
    match (n(0..4), n(5..7), n(8..10)) {
        (Some(a), Some(m), Some(d)) => crate::util::unix_de(a, m, d).is_some_and(|t| t + 86_400 > ahora),
        _ => false,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn clasifica() {
        use Categoria::*;
        assert_eq!(clasificar(Some("Critical"), true, false, false, false), SeguridadCritica);
        assert_eq!(clasificar(None, true, false, false, false), Importante);
        assert_eq!(clasificar(None, false, false, true, false), Opcional);
        // Una vista previa opcional no pasa a importante por llevar la categoría de seguridad.
        assert_eq!(clasificar(None, true, false, true, false), Opcional);
        assert_eq!(clasificar(None, false, false, false, false), Recomendada);
        assert_eq!(clasificar(Some("Critical"), true, true, false, true), Beta);
    }

    #[test]
    fn version_en_el_titulo() {
        assert_eq!(version_del_titulo("Realtek - MEDIA - 6.0.9700.1").as_deref(), Some("6.0.9700.1"));
        assert_eq!(version_del_titulo("Controlador sin versión"), None);
        assert_eq!(version_del_titulo(""), None);
    }

    #[test]
    fn pausas() {
        let ahora = crate::util::unix_de(2026, 12, 16).unwrap();
        assert!(!pausa_vigente("2026-03-25T19:55:02Z", ahora));
        assert!(pausa_vigente("2026-12-20T00:00:00Z", ahora));
        assert!(!pausa_vigente("no es fecha", ahora));
    }

    #[test]
    fn fechas_ole() {
        assert_eq!(fecha_ole(25_569.0 + 20_000.0), Some(20_000 * 86_400));
        assert_eq!(fecha_ole(0.0), None);
    }
}
