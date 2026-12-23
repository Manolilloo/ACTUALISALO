//! El icono de cada programa instalado. Solo lee archivos de este equipo: no abre ningún programa ni
//! sale a la red.
//!
//! Los lee otro proceso de ACTUALISALO, que termina en cuanto acaba. Windows carga para esto medio
//! Explorador, que si no se quedaría ocupando memoria, y un icono estropeado no puede cerrar la ventana.

use crate::inventario::registro::{es_instalador, partir_icono, RUTA};
use crate::modelo::{Accion, Destino, Fila};
use crate::proveedores::portables;
use crate::util::{ruta_local, Clave};
use std::ffi::c_void;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use windows::core::HSTRING;
use windows::Management::Deployment::PackageManager;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SHDefExtractIconW, SIIGBF_ICONONLY};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

const NVIDIA: &str = "nvidia";
const PORTABLE: &str = "portable";
/// Archivos que se miran, como mucho, en la carpeta de un programa.
const MAXIMO: usize = 500;
/// Con esto arranca el proceso que los lee.
pub const ORDEN: &str = "--leer-iconos";
/// Si algo lo deja atascado, termina solo.
const LIMITE: Duration = Duration::from_secs(20);

/// Clave y el icono en cada tamaño.
type Leidos = Vec<(String, Vec<Icono>)>;

/// Cuadrado. Cada punto: rojo, verde, azul y opacidad, con los colores ya multiplicados por ella.
#[derive(Clone, Debug, PartialEq)]
pub struct Icono {
    pub lado: u32,
    pub pixeles: Vec<u8>,
}

/// Como `clave`, para una fila de la lista. `portables` es la carpeta que ha indicado el usuario.
pub fn de_fila(f: &Fila, portables: &str) -> Option<String> {
    if f.proveedor == portables::ID {
        return Some(format!("{PORTABLE}:{}|{portables}", f.id.split_once(':')?.1));
    }
    let destino = match f.accion {
        Accion::AbrirApp(d) => Some(d),
        _ => None,
    };
    clave(f.clave_instalado.as_deref(), destino)
}

/// Por dónde buscar el icono de algo. `None`: no tiene dónde.
pub fn clave(instalado: Option<&str>, destino: Option<Destino>) -> Option<String> {
    if destino == Some(Destino::NvidiaApp) {
        return Some(NVIDIA.into());
    }
    instalado.filter(|c| ["hklm64:", "hklm32:", "hkcu:", "appx:"].iter().any(|p| c.starts_with(p))).map(String::from)
}

/// Lee el icono de cada pareja de clave y nombre, en todos los tamaños pedidos. Espera a que acabe: para
/// un hilo propio.
pub fn leer(pedidos: &[(String, String)], lados: &[u32]) -> Leidos {
    let abrir = || Command::new(std::env::current_exe()?).arg(ORDEN).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let Ok(mut otro) = abrir() else { return vec![] };
    let mandado = otro.stdin.take().is_some_and(|e| serde_json::to_writer(e, &(pedidos, lados)).is_ok());
    let v = otro.stdout.take().filter(|_| mandado).map(recibir).unwrap_or_default();
    let _ = otro.wait();
    v
}

/// Lo que hace el otro proceso: los lee y los va mandando.
pub fn atender() {
    std::thread::spawn(|| {
        std::thread::sleep(LIMITE);
        std::process::exit(1);
    });
    servir(std::io::stdin().lock(), std::io::stdout().lock());
}

/// De cada programa, una línea con su clave y sus tamaños, y detrás los puntos.
fn servir(entrada: impl Read, mut salida: impl Write) {
    let Ok((pedidos, lados)) = serde_json::from_reader::<_, (Vec<(String, String)>, Vec<u32>)>(entrada) else { return };
    // Las apps de la Store se piden a Windows, que para esto quiere un hilo así.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
    for (clave, nombre) in pedidos {
        let todos = |l: Lugar| lados.iter().map(|n| l.leer(*n)).collect::<Option<Vec<_>>>();
        let Some(v) = lugares(&clave, &nombre).into_iter().find_map(todos) else { continue };
        let mut datos = serde_json::to_vec(&(clave, v.iter().map(|i| i.lado).collect::<Vec<_>>())).unwrap_or_default();
        datos.push(b'\n');
        v.iter().for_each(|i| datos.extend(&i.pixeles));
        if salida.write_all(&datos).is_err() {
            break;
        }
    }
    let _ = salida.flush();
    if com {
        unsafe { CoUninitialize() };
    }
}

/// Hasta donde haya llegado: si el otro proceso se corta, valen los que ya había mandado.
fn recibir(salida: impl Read) -> Leidos {
    let (mut r, mut v) = (BufReader::new(salida), vec![]);
    let mut uno = || {
        let mut linea = String::new();
        r.read_line(&mut linea).ok()?;
        let (clave, lados): (String, Vec<u32>) = serde_json::from_str(&linea).ok()?;
        let iconos = lados.into_iter().map(|lado| {
            let mut pixeles = vec![0; (lado.min(1024).pow(2) * 4) as usize];
            r.read_exact(&mut pixeles).ok()?;
            Some(Icono { lado, pixeles })
        });
        Some((clave, iconos.collect::<Option<Vec<_>>>()?))
    };
    while let Some(x) = uno() {
        v.push(x);
    }
    v
}

enum Lugar {
    /// Un archivo y el número de icono dentro de él.
    Archivo(PathBuf, i32),
    /// Una app de la Store, por su nombre para Windows.
    App(String),
}

impl Lugar {
    fn leer(&self, lado: u32) -> Option<Icono> {
        match self {
            Self::Archivo(ruta, n) => de_archivo(ruta, *n, lado),
            Self::App(id) => de_app(id, lado),
        }
    }
}

/// De más a menos fiable.
fn lugares(clave: &str, nombre: &str) -> Vec<Lugar> {
    if clave == NVIDIA {
        return crate::abrir::nvidia_app().map(|p| Lugar::Archivo(p, 0)).into_iter().collect();
    }
    match clave.split_once(':') {
        Some((PORTABLE, cual)) => cual.split_once('|').and_then(|(id, carpeta)| portables::archivo(id, carpeta)).map(|p| Lugar::Archivo(p, 0)).into_iter().collect(),
        Some(("appx", paquete)) => app(paquete).map(Lugar::App).into_iter().collect(),
        Some((fuente, sub)) => del_registro(fuente, sub, nombre),
        None => vec![],
    }
}

fn del_registro(fuente: &str, sub: &str, nombre: &str) -> Vec<Lugar> {
    let (raiz, vista) = match fuente {
        "hklm64" => (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        "hklm32" => (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        "hkcu" => (HKEY_CURRENT_USER, KEY_WOW64_64KEY),
        _ => return vec![],
    };
    let Some(k) = Clave::abrir(raiz, &format!(r"{RUTA}\{sub}"), vista) else { return vec![] };
    let propio = k.texto("DisplayIcon").and_then(|t| partir_icono(&t));
    let suya = propio.as_ref().and_then(|(p, _)| p.parent()).map(Path::to_path_buf);
    let carpetas = [k.texto("InstallLocation").and_then(|t| ruta_local(&t)), suya];
    // Un desinstalador suele llevar un icono cualquiera: solo si no hay nada mejor.
    let (ajeno, propio): (Vec<_>, Vec<_>) = propio.into_iter().partition(|(p, _)| es_instalador(p));
    propio
        .into_iter()
        .chain(carpetas.into_iter().flatten().filter_map(|c| en_carpeta(&c, nombre)).map(|p| (p, 0)))
        .chain(de_msi(sub))
        .chain(ajeno)
        .map(|(p, n)| Lugar::Archivo(p, n))
        .collect()
}

/// El programa que se llama como lo instalado, en su carpeta o en `bin`.
fn en_carpeta(carpeta: &Path, nombre: &str) -> Option<PathBuf> {
    let simple = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let nombre = simple(nombre);
    let parecido = |p: &PathBuf| {
        let propio = simple(p.file_stem()?.to_str()?);
        let sirve = p.extension()?.eq_ignore_ascii_case("exe") && propio.len() > 2 && nombre.contains(&propio) && !es_instalador(p);
        sirve.then_some(propio.len())
    };
    [carpeta.to_path_buf(), carpeta.join("bin")]
        .iter()
        .flat_map(|c| std::fs::read_dir(c).into_iter().flatten().take(MAXIMO).flatten())
        .filter_map(|e| Some((parecido(&e.path())?, e.path())))
        .max_by_key(|(n, _)| *n)
        .map(|(_, p)| p)
}

/// Lo instalado con MSI guarda su icono aparte.
fn de_msi(sub: &str) -> Option<(PathBuf, i32)> {
    let codigo = codigo_msi(sub)?;
    [(HKEY_LOCAL_MACHINE, r"SOFTWARE\Classes\Installer\Products"), (HKEY_CURRENT_USER, r"Software\Microsoft\Installer\Products")]
        .into_iter()
        .find_map(|(raiz, ruta)| partir_icono(&Clave::abrir(raiz, &format!(r"{ruta}\{codigo}"), KEY_WOW64_64KEY)?.texto("ProductIcon")?))
}

/// Windows Installer escribe el código de producto con las cifras de cada parte del revés.
fn codigo_msi(guid: &str) -> Option<String> {
    let c: Vec<char> = guid.strip_prefix('{')?.strip_suffix('}')?.chars().filter(|c| *c != '-').collect();
    if c.len() != 32 || !c.iter().all(char::is_ascii_hexdigit) {
        return None;
    }
    let partes = [&c[..8], &c[8..12], &c[12..16]].into_iter().chain(c[16..].chunks(2));
    Some(partes.flat_map(|p| p.iter().rev()).collect())
}

/// `nombre_versión_arquitectura_recurso_editor` → cómo llama Windows a su app principal.
fn app(paquete: &str) -> Option<String> {
    let familia = format!("{}_{}", paquete.split('_').next()?, paquete.rsplit('_').next()?);
    let paquetes = PackageManager::new().ok()?.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(familia)).ok()?;
    let id = paquetes.into_iter().find_map(|p| p.GetAppListEntries().ok()?.GetAt(0).ok()?.AppUserModelId().ok())?;
    Some(id.to_string_lossy())
}

pub fn de_archivo(ruta: &Path, numero: i32, lado: u32) -> Option<Icono> {
    let mut h = HICON::default();
    let mut partes = ICONINFO::default();
    unsafe {
        // Sin iconos dentro no es un error, pero no devuelve ninguno.
        let _ = SHDefExtractIconW(&HSTRING::from(ruta.as_os_str()), numero, 0, Some(&mut h), None, lado);
        if h.0.is_null() {
            return None;
        }
        let bien = GetIconInfo(h, &mut partes);
        let _ = DestroyIcon(h);
        bien.ok()?;
    }
    let (color, mascara) = (puntos(partes.hbmColor), puntos(partes.hbmMask));
    let (lado, mut p) = color?;
    if p.chunks_exact(4).all(|p| p[3] == 0) {
        // Icono antiguo, sin opacidad: la dice la máscara, negra donde se ve.
        let (_, m) = mascara.filter(|m| m.0 == lado)?;
        for (p, m) in p.chunks_exact_mut(4).zip(m.chunks_exact(4)) {
            p[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    multiplicar(&mut p);
    terminar(lado, p)
}

fn de_app(id: &str, lado: u32) -> Option<Icono> {
    let n = lado as i32;
    let (lado, mut p) = unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(format!(r"shell:AppsFolder\{id}")), None::<&IBindCtx>).ok()?;
        puntos(f.GetImage(SIZE { cx: n, cy: n }, SIIGBF_ICONONLY).ok()?)?
    };
    // Windows no dice si los colores vienen ya multiplicados. Si alguno pasa de su opacidad, no.
    if p.chunks_exact(4).any(|p| p[..3].iter().any(|c| *c > p[3])) {
        multiplicar(&mut p);
    }
    terminar(lado, p)
}

fn multiplicar(pixeles: &mut [u8]) {
    for p in pixeles.chunks_exact_mut(4) {
        let a = u16::from(p[3]);
        for c in &mut p[..3] {
            *c = (u16::from(*c) * a / 255) as u8;
        }
    }
}

/// De azul, verde y rojo a rojo, verde y azul. Uno en blanco no sirve.
fn terminar(lado: u32, mut pixeles: Vec<u8>) -> Option<Icono> {
    pixeles.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    pixeles.chunks_exact(4).any(|p| p[3] != 0).then_some(Icono { lado, pixeles })
}

/// Los puntos de una imagen cuadrada de Windows, de arriba abajo. La libera.
fn puntos(b: HBITMAP) -> Option<(u32, Vec<u8>)> {
    if b.0.is_null() {
        return None;
    }
    let mut datos = BITMAP::default();
    let mut v = vec![];
    unsafe {
        let bien = GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut datos as *mut _ as *mut c_void)) != 0;
        let lado = datos.bmWidth;
        if bien && lado == datos.bmHeight && (1..=1024).contains(&lado) {
            let cabecera = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: lado, biHeight: -lado, biPlanes: 1, biBitCount: 32, ..Default::default() };
            // Sitio para la tabla de colores que Windows puede escribir detrás de la cabecera.
            let mut info = [BITMAPINFO { bmiHeader: cabecera, ..Default::default() }; 2];
            v.resize((lado * lado * 4) as usize, 0);
            let dc = GetDC(None);
            let lineas = GetDIBits(dc, b, 0, lado as u32, Some(v.as_mut_ptr() as *mut c_void), info.as_mut_ptr(), DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            if lineas != lado {
                v.clear();
            }
        }
        let _ = DeleteObject(b.into());
    }
    (!v.is_empty()).then_some((datos.bmWidth as u32, v))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn saca_el_icono_de_un_programa() {
        let explorador = Path::new(r"C:\Windows\explorer.exe");
        for lado in [32, 48, 72] {
            let i = de_archivo(explorador, 0, lado).unwrap();
            assert_eq!((i.lado, i.pixeles.len()), (lado, (lado * lado * 4) as usize));
            assert!(i.pixeles.chunks_exact(4).all(|p| p[..3].iter().all(|c| *c <= p[3])), "colores ya multiplicados");
        }
        assert_eq!(de_archivo(Path::new(r"C:\Windows\win.ini"), 0, 32), None);
        assert_eq!(de_archivo(Path::new(r"C:\no existe.exe"), 0, 32), None);
    }

    /// La app de Configuración está en todos los Windows 11.
    #[test]
    fn saca_el_icono_de_una_app_de_windows() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let Some(i) = de_app("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", 48) else { return };
        assert_eq!(i.lado, 48);
        assert!(i.pixeles.chunks_exact(4).all(|p| p[..3].iter().all(|c| *c <= p[3])), "colores ya multiplicados");
    }

    #[test]
    fn solo_lo_que_esta_instalado() {
        assert_eq!(clave(Some("hkcu:spotify"), None).as_deref(), Some("hkcu:spotify"));
        assert_eq!(clave(Some("driver:x"), Some(Destino::NvidiaApp)).as_deref(), Some(NVIDIA));
        for c in [None, Some("driver:x"), Some("herramienta:flutter"), Some("")] {
            assert_eq!(clave(c, None), None);
        }
    }

    /// Todo menos abrir el otro proceso.
    #[test]
    fn los_iconos_van_y_vuelven() {
        let d = std::env::temp_dir().join(format!("actualisalo-portables-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::copy(r"C:\Windows\regedit.exe", d.join("rufus-4.11.exe")).unwrap();
        let rufus = format!("portable:Rufus.Rufus|{}", d.display());
        let pedidos = [("hkcu:no-existe-de-verdad", "Nada"), (rufus.as_str(), "Rufus portable"), ("appx:no_1_x64__existe", "Nada")];
        let mut salida = vec![];
        servir(&serde_json::to_vec(&(pedidos, [32, 48])).unwrap()[..], &mut salida);
        let v = recibir(&salida[..]);
        assert_eq!(v.len(), 1, "solo el que existe");
        assert_eq!((v[0].0.as_str(), v[0].1[0].lado, v[0].1[1].lado), (rufus.as_str(), 32, 48));
        assert_eq!(v[0].1[1], de_archivo(Path::new(r"C:\Windows\regedit.exe"), 0, 48).unwrap());
        assert!(recibir(&salida[..salida.len() - 1]).is_empty(), "uno a medias no vale");
        assert!(recibir(&b"cualquier cosa"[..]).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn codigo_de_producto_del_reves() {
        assert_eq!(codigo_msi("{00000409-78E1-11D2-B60F-006097C998E7}").as_deref(), Some("904000001E872D116BF00006799C897E"));
        assert_eq!(codigo_msi("spotify"), None);
        assert_eq!(codigo_msi("{corto}"), None);
    }

    #[test]
    fn el_programa_se_llama_como_lo_instalado() {
        let d = std::env::temp_dir().join(format!("actualisalo-iconos-{}", std::process::id()));
        std::fs::create_dir_all(d.join("bin")).unwrap();
        for a in ["steam.exe", "uninstall.exe", "otro.exe", "st.exe", r"bin\steamservice.exe"] {
            std::fs::write(d.join(a), "").unwrap();
        }
        assert_eq!(en_carpeta(&d, "Steam"), Some(d.join("steam.exe")));
        assert_eq!(en_carpeta(&d, "Firefox"), None);
        std::fs::remove_dir_all(d).unwrap();
    }
}
