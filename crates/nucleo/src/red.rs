//! HTTPS mínimo sobre WinHTTP: usa el TLS y el proxy de Windows y evita traer un cliente entero.

use crate::modelo::Aviso;
use crate::util::texto_de_error;
use std::ffi::c_void;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

const MAXIMO: usize = 4 << 20;

struct Asa(*mut c_void);

impl Asa {
    fn nueva(p: *mut c_void) -> Result<Self, Aviso> {
        if p.is_null() { Err(error(windows::core::Error::from_thread())) } else { Ok(Self(p)) }
    }
}
impl Drop for Asa {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn error(e: windows::core::Error) -> Aviso {
    Aviso::con("sin_red", texto_de_error(&e))
}

/// GET por HTTPS. Las redirecciones a HTTP las rechaza WinHTTP por defecto.
pub fn pedir(servidor: &str, puerto: u16, ruta: &str) -> Result<Vec<u8>, Aviso> {
    let mut cuerpo = vec![];
    recibir(servidor, puerto, ruta, &mut |b| {
        cuerpo.extend_from_slice(b);
        if cuerpo.len() > MAXIMO { Err(Aviso::new("respuesta_enorme")) } else { Ok(()) }
    })?;
    Ok(cuerpo)
}

/// El buzón de quien hace la app. Es su dirección pública, no una clave.
const BUZON: &str = "buzon-apps.fastify-amigos.workers.dev";

/// Lleva un fallo o una idea al buzón. Solo sale lo escrito, la versión y «Windows 11». Devuelve por qué no, si no lo admite.
pub fn avisar(idea: bool, texto: &str, nombre: &str) -> Result<(), String> {
    let carta = serde_json::json!({ "app": "actualisalo", "kind": if idea { "idea" } else { "fallo" }, "text": texto, "name": nombre,
        "version": env!("CARGO_PKG_VERSION"), "system": "Windows 11" }).to_string();
    let (codigo, cuerpo) = enviar(BUZON, carta.as_bytes()).map_err(|_| String::new())?;
    if codigo == 200 {
        return Ok(());
    }
    Err(serde_json::from_slice::<serde_json::Value>(&cuerpo).ok().and_then(|v| v["message"].as_str().map(String::from)).unwrap_or_default())
}

fn enviar(servidor: &str, carta: &[u8]) -> Result<(u32, Vec<u8>), Aviso> {
    unsafe {
        let sesion = Asa::nueva(WinHttpOpen(w!("Mozilla/5.0"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(sesion.0, 5_000, 5_000, 5_000, 8_000).map_err(error)?;
        let conexion = Asa::nueva(WinHttpConnect(sesion.0, &HSTRING::from(servidor), 443, 0))?;
        let peticion = Asa::nueva(WinHttpOpenRequest(conexion.0, w!("POST"), w!("/"), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        let cabeza: Vec<u16> = "Content-Type: application/json".encode_utf16().collect();
        WinHttpSendRequest(peticion.0, Some(&cabeza), Some(carta.as_ptr() as _), carta.len() as u32, carta.len() as u32, 0).map_err(error)?;
        WinHttpReceiveResponse(peticion.0, std::ptr::null_mut()).map_err(error)?;
        let (mut codigo, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(peticion.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut codigo as *mut _ as _), &mut n, std::ptr::null_mut())
            .map_err(error)?;
        let (mut bloque, mut leidos) = (vec![0u8; 4 << 10], 0);
        WinHttpReadData(peticion.0, bloque.as_mut_ptr() as _, bloque.len() as u32, &mut leidos).map_err(error)?;
        bloque.truncate(leidos as usize);
        Ok((codigo, bloque))
    }
}

/// Baja un archivo. Buscar no lo usa: lo vigila `tests/limites.rs`. Quien lo llama comprueba el hash.
pub fn bajar(servidor: &str, ruta: &str, destino: &std::path::Path, maximo: u64, cancelado: &dyn Fn() -> bool, progreso: &dyn Fn(u64)) -> Result<(), Aviso> {
    use std::io::Write;
    let mal = |_| Aviso::new("sin_carpeta");
    let mut f = std::fs::File::create(destino).map_err(mal)?;
    let mut n = 0;
    recibir(servidor, 443, ruta, &mut |b| {
        n += b.len() as u64;
        if cancelado() {
            return Err(Aviso::new("cancelado"));
        }
        if n > maximo {
            return Err(Aviso::new("respuesta_enorme"));
        }
        progreso(n);
        f.write_all(b).map_err(mal)
    })
}

fn recibir(servidor: &str, puerto: u16, ruta: &str, trozo: &mut dyn FnMut(&[u8]) -> Result<(), Aviso>) -> Result<(), Aviso> {
    unsafe {
        // Agente genérico: no identifica al usuario ni al equipo.
        let sesion = Asa::nueva(WinHttpOpen(w!("Mozilla/5.0"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(sesion.0, 5_000, 5_000, 5_000, 8_000).map_err(error)?;
        let conexion = Asa::nueva(WinHttpConnect(sesion.0, &HSTRING::from(servidor), puerto, 0))?;
        let peticion = Asa::nueva(WinHttpOpenRequest(conexion.0, w!("GET"), &HSTRING::from(ruta), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(peticion.0, None, None, 0, 0, 0).map_err(error)?;
        WinHttpReceiveResponse(peticion.0, std::ptr::null_mut()).map_err(error)?;
        let (mut codigo, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(peticion.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut codigo as *mut _ as _), &mut n, std::ptr::null_mut())
            .map_err(error)?;
        if codigo != 200 {
            return Err(Aviso::con("respuesta_http", codigo.to_string()));
        }
        let mut bloque = vec![0u8; 64 << 10];
        loop {
            let mut leidos = 0;
            WinHttpReadData(peticion.0, bloque.as_mut_ptr() as _, bloque.len() as u32, &mut leidos).map_err(error)?;
            if leidos == 0 {
                return Ok(());
            }
            trozo(&bloque[..leidos as usize])?;
        }
    }
}

#[cfg(test)]
mod pruebas {
    /// Escribe de verdad en el buzón: se lanza a mano.
    #[test]
    #[ignore]
    fn el_buzon_recibe() {
        assert_eq!(super::avisar(false, "Mensaje de prueba desde Actualísalo: todo va bien.", ""), Ok(()));
        assert!(super::avisar(false, "a", "").unwrap_err().contains("palabra"));
    }
    /// Puerto local cerrado: la misma vía de error que una red caída.
    #[test]
    fn sin_conexion_da_error_y_no_bloquea() {
        let t = std::time::Instant::now();
        assert_eq!(super::pedir("127.0.0.1", 1, "/").unwrap_err().codigo, "sin_red");
        assert!(t.elapsed().as_secs() < 15);
    }
}
