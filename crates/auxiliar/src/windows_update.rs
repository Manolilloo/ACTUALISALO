//! Windows Update y drivers. Solo recibe el identificador: la actualización se vuelve a buscar aquí.

use instalar::{Clase, Fallo, Hecho};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::{implement, Interface, Ref, Result as R, BSTR};
use windows::Win32::System::Com::*;
use windows::Win32::System::UpdateAgent::*;

/// Windows serializa estas operaciones; aquí también.
#[derive(Default)]
pub struct WindowsUpdate(Mutex<()>);

#[implement(IDownloadCompletedCallback, IDownloadProgressChangedCallback, IInstallationCompletedCallback, IInstallationProgressChangedCallback)]
struct Aviso(Sender<()>);

impl IDownloadCompletedCallback_Impl for Aviso_Impl {
    fn Invoke(&self, _: Ref<IDownloadJob>, _: Ref<IDownloadCompletedCallbackArgs>) -> R<()> {
        let _ = self.0.send(());
        Ok(())
    }
}
impl IDownloadProgressChangedCallback_Impl for Aviso_Impl {
    fn Invoke(&self, _: Ref<IDownloadJob>, _: Ref<IDownloadProgressChangedCallbackArgs>) -> R<()> {
        Ok(())
    }
}
impl IInstallationCompletedCallback_Impl for Aviso_Impl {
    fn Invoke(&self, _: Ref<IInstallationJob>, _: Ref<IInstallationCompletedCallbackArgs>) -> R<()> {
        let _ = self.0.send(());
        Ok(())
    }
}
impl IInstallationProgressChangedCallback_Impl for Aviso_Impl {
    fn Invoke(&self, _: Ref<IInstallationJob>, _: Ref<IInstallationProgressChangedCallbackArgs>) -> R<()> {
        Ok(())
    }
}

const PULSO: Duration = Duration::from_millis(300);

fn mal(e: windows::core::Error) -> Fallo {
    traducir(e.code().0)
}

/// Solo se repite lo que es claramente de red o de servidor.
pub fn traducir(hr: i32) -> Fallo {
    let dato = format!("0x{hr:08X}");
    match hr as u32 {
        // Sin conexión, tiempo agotado o servidor ocupado.
        c if instalar::es_de_red(c) => Fallo::con(Clase::Temporal, "wu_red", dato),
        0x8024_0016 => Fallo::new(Clase::Ocupado, "otra_instalacion"),
        0x8007_0070 => Fallo::new(Clase::Definitivo, "sin_espacio"),
        _ => Fallo::con(Clase::Definitivo, "wu_fallo", dato),
    }
}

/// Si Windows ni siquiera empieza, por ejemplo porque está instalando otra cosa, el código de la
/// actualización viene a cero y el motivo está en el del conjunto.
fn el_bueno(de_esta: i32, del_conjunto: i32) -> i32 {
    if de_esta != 0 { de_esta } else { del_conjunto }
}

impl WindowsUpdate {
    pub fn descargar(&self, id: &str, avance: &dyn Fn(u8), cancelado: &dyn Fn() -> bool) -> Result<(), Fallo> {
        let _turno = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if cancelado() {
            return Err(Fallo::new(Clase::Cancelado, "cancelado"));
        }
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let (sesion, lista) = buscar(id)?;
            if lista.get_Item(0).and_then(|u| u.IsDownloaded()).map_err(mal)?.as_bool() {
                return Ok(());
            }
            let d = sesion.CreateUpdateDownloader().map_err(mal)?;
            d.SetUpdates(&lista).map_err(mal)?;
            let (tx, rx) = channel();
            let aviso: IDownloadCompletedCallback = Aviso(tx).into();
            let trabajo = d.BeginDownload(&aviso.cast::<IDownloadProgressChangedCallback>().map_err(mal)?, &aviso, &Default::default()).map_err(mal)?;
            while rx.recv_timeout(PULSO).is_err() && !trabajo.IsCompleted().map_err(mal)?.as_bool() {
                if cancelado() {
                    let _ = trabajo.RequestAbort();
                    let _ = d.EndDownload(&trabajo);
                    return Err(Fallo::new(Clase::Cancelado, "cancelado"));
                }
                if let Ok(p) = trabajo.GetProgress().and_then(|p| p.PercentComplete()) {
                    avance(p.clamp(0, 100) as u8);
                }
            }
            let r = d.EndDownload(&trabajo).map_err(mal)?;
            match r.ResultCode().map_err(mal)? {
                c if c == orcSucceeded => Ok(()),
                _ => Err(traducir(el_bueno(r.GetUpdateResult(0).and_then(|u| u.HResult()).map_err(mal)?, r.HResult().map_err(mal)?))),
            }
        }
    }

    pub fn instalar(&self, id: &str, avance: &dyn Fn(u8)) -> Result<Hecho, Fallo> {
        let _turno = self.0.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let (sesion, lista) = buscar(id)?;
            if !lista.get_Item(0).and_then(|u| u.IsDownloaded()).map_err(mal)?.as_bool() {
                return Err(Fallo::new(Clase::Definitivo, "sin_descarga"));
            }
            let i = sesion.CreateUpdateInstaller().map_err(mal)?;
            if i.IsBusy().map_err(mal)?.as_bool() {
                return Err(Fallo::new(Clase::Ocupado, "otra_instalacion"));
            }
            if i.RebootRequiredBeforeInstallation().map_err(mal)?.as_bool() {
                return Err(Fallo::new(Clase::Atencion, "reinicio_previo"));
            }
            i.SetUpdates(&lista).map_err(mal)?;
            i.SetAllowSourcePrompts(false.into()).map_err(mal)?;
            // Muchos drivers declaran que podrían preguntar algo. Así, o va en silencio o falla.
            i.cast::<IUpdateInstaller2>().and_then(|i| i.SetForceQuiet(true.into())).map_err(mal)?;
            let (tx, rx) = channel();
            let aviso: IInstallationCompletedCallback = Aviso(tx).into();
            let trabajo = i.BeginInstall(&aviso.cast::<IInstallationProgressChangedCallback>().map_err(mal)?, &aviso, &Default::default()).map_err(mal)?;
            // Desde aquí, perder el contacto no significa que no se haya instalado.
            let incierto = |e: windows::core::Error| Fallo::con(Clase::Incierto, "wu_fallo", format!("0x{:08X}", e.code().0));
            while rx.recv_timeout(PULSO).is_err() && !trabajo.IsCompleted().map_err(incierto)?.as_bool() {
                if let Ok(p) = trabajo.GetProgress().and_then(|p| p.PercentComplete()) {
                    avance(p.clamp(0, 100) as u8);
                }
            }
            let r = i.EndInstall(&trabajo).map_err(incierto)?;
            let uno = r.GetUpdateResult(0).map_err(incierto)?;
            match uno.ResultCode().map_err(incierto)? {
                c if c == orcSucceeded => Ok(Hecho { reinicio: r.RebootRequired().map_err(incierto)?.as_bool(), avisos: vec![] }),
                _ => Err(traducir(el_bueno(uno.HResult().map_err(incierto)?, r.HResult().map_err(incierto)?))),
            }
        }
    }
}

/// La única actualización con ese identificador, si de verdad se puede instalar sin preguntar.
unsafe fn buscar(id: &str) -> Result<(IUpdateSession, IUpdateCollection), Fallo> {
    if !instalar::protocolo::guid_valido(id) {
        return Err(Fallo::new(Clase::Definitivo, "paquete_no_valido"));
    }
    let sesion: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER).map_err(mal)?;
    let buscador = sesion.CreateUpdateSearcher().map_err(mal)?;
    let r = buscador.Search(&BSTR::from(format!("UpdateID='{id}' and IsInstalled=0 and IsHidden=0 and DeploymentAction=*"))).map_err(mal)?;
    let lista = r.Updates().map_err(mal)?;
    if lista.Count().map_err(mal)? != 1 {
        return Err(Fallo::new(Clase::Definitivo, "wu_ya_no_la_ofrece"));
    }
    let u = lista.get_Item(0).map_err(mal)?;
    if let Ok(d) = u.cast::<IWindowsDriverUpdate>() {
        if d.DriverClass().is_ok_and(|c| String::from_utf16_lossy(&c).eq_ignore_ascii_case("firmware")) {
            return Err(Fallo::new(Clase::Definitivo, "firmware_no"));
        }
    }
    if !u.EulaAccepted().map_err(mal)?.as_bool() {
        return Err(Fallo::new(Clase::Atencion, "wu_licencia"));
    }
    Ok((sesion, lista))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_repite_lo_de_red() {
        for c in [0x8007_2EE7u32, 0x8024_0438, 0x8024_402C] {
            assert_eq!(traducir(c as i32).clase, Clase::Temporal);
        }
        assert_eq!(traducir(0x8024_0016u32 as i32).clase, Clase::Ocupado);
        assert_eq!(traducir(el_bueno(0, 0x8024_0016u32 as i32)).clase, Clase::Ocupado);
        assert_eq!(traducir(0x800F_0922u32 as i32), Fallo::con(Clase::Definitivo, "wu_fallo", "0x800F0922"));
    }
}
