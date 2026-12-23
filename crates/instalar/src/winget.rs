//! WinGet por su línea de órdenes oficial, con argumentos fijos y su código de salida numérico. Nunca
//! se lee su texto, que está traducido.
//!
//! ¿Por qué no la API? Su servidor usa siempre la carpeta temporal del usuario, también elevado, y
//! desde ahí ejecuta el instalador. Con la línea de órdenes se puede llevar a una carpeta protegida.

use crate::protocolo::Paquete;
use crate::{confianza, Clase, Fallo, Hecho};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Management::Deployment::PackageManager;

const FAMILIA: &str = "Microsoft.DesktopAppInstaller_8wekyb3d8bbwe";
const SIN_VENTANA: u32 = 0x0800_0000;
/// El catálogo oficial. La compilación de pruebas usa uno propio, con instaladores inofensivos.
const FUENTE: &str = if cfg!(feature = "catalogo-pruebas") { "pruebas" } else { "winget" };
const COMUNES: [&str; 8] = ["--exact", "--source", FUENTE, "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity", "--authentication-mode", "silent"];

pub struct Winget {
    ejecutable: PathBuf,
    /// Carpeta temporal en la que WinGet descarga y desde la que ejecuta.
    temporal: PathBuf,
}

impl Winget {
    /// El ejecutable real del paquete, que solo Windows puede cambiar. El alias del usuario no sirve:
    /// cualquier programa suyo podría sustituirlo.
    pub fn instalado(temporal: PathBuf) -> Result<Self, Fallo> {
        let buscar = || -> windows::core::Result<PathBuf> {
            for p in PackageManager::new()?.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(FAMILIA))? {
                let e = PathBuf::from(p.InstalledPath()?.to_os_string()).join("winget.exe");
                if e.is_file() {
                    return Ok(e);
                }
            }
            Err(windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult().into())
        };
        let ejecutable = buscar().map_err(|_| Fallo::new(Clase::Definitivo, "winget_ausente"))?;
        Ok(Self { ejecutable, temporal })
    }

    /// Para pruebas: otro ejecutable en lugar del real.
    pub fn con_ejecutable(ejecutable: PathBuf, temporal: PathBuf) -> Self {
        Self { ejecutable, temporal }
    }

    /// Descarga a `carpeta`, comprueba hash y firma, y lo guarda para cuando toque instalar.
    /// Devuelve `true` si está firmado.
    pub fn descargar(&self, p: &Paquete, carpeta: &Path, cancelado: &dyn Fn() -> bool) -> Result<bool, Fallo> {
        validar(p)?;
        let mal = |_| Fallo::new(Clase::Definitivo, "sin_carpeta");
        let _ = std::fs::remove_dir_all(carpeta);
        std::fs::create_dir_all(carpeta).map_err(mal)?;
        let mut codigo = self.ejecutar(&argumentos_descarga(p, carpeta, true), Some(cancelado))?;
        // Puede que la versión nueva ya no traiga el mismo tipo de instalador.
        if codigo == 0x8A15_0010 && (p.instalador.is_some() || p.arquitectura.is_some()) {
            codigo = self.ejecutar(&argumentos_descarga(p, carpeta, false), Some(cancelado))?;
        }
        if codigo != 0 {
            return Err(traducir(codigo).unwrap_or_else(|| Fallo::new(Clase::Incierto, "winget_codigo")));
        }
        let (instalador, hash) = leer_descarga(carpeta)?;
        let firmado = confianza::exigir(&instalador, &hash)?;
        std::fs::create_dir_all(self.guardado(p)).map_err(mal)?;
        std::fs::rename(&instalador, self.guardado(p).join(hash)).map_err(mal)?;
        Ok(firmado)
    }

    /// Instala lo ya descargado. WinGet vuelve a comprobar el hash antes de ejecutarlo.
    pub fn instalar(&self, p: &Paquete) -> Result<Hecho, Fallo> {
        validar(p)?;
        let guardado = std::fs::read_dir(self.guardado(p)).ok().and_then(|mut d| d.next()?.ok()).ok_or_else(|| Fallo::new(Clase::Definitivo, "sin_descarga"))?;
        // Donde WinGet lo busca, con el hash por nombre. Se lo lleva al usarlo: por eso es otro enlace
        // al mismo archivo y el guardado sirve para reintentar.
        let sitio = self.temporal.join("WinGet").join(format!("{}.{}", p.id, p.version)).join(guardado.file_name());
        let mal = |_| Fallo::new(Clase::Definitivo, "sin_carpeta");
        std::fs::create_dir_all(sitio.parent().expect("siempre tiene")).map_err(mal)?;
        if !sitio.is_file() {
            std::fs::hard_link(guardado.path(), &sitio).map_err(mal)?;
        }
        let antes = para_el_arranque();
        let mut a: Vec<String> = ["upgrade", "--silent", "--id", &p.id, "--version", &p.version].map(String::from).into();
        a.extend(COMUNES.map(String::from));
        let codigo = self.ejecutar(&a, None)?;
        // WinGet le cambia el nombre al usarlo. Si sigue ahí, eligió otro instalador: comprobó su
        // hash, pero su firma no la hemos visto.
        let avisos = if sitio.is_file() { vec!["firma_sin_comprobar".to_string()] } else { vec![] };
        match traducir(codigo) {
            // WinGet suele devolver 0 aunque haya que reiniciar, y solo lo cuenta en su texto.
            None => Ok(Hecho { reinicio: matches!(codigo, 0x8A15_0109 | 0x8A15_010B) || falta_reiniciar(&antes, &para_el_arranque()), avisos }),
            Some(f) => Err(f),
        }
    }

    /// Carpeta con un solo archivo: el instalador comprobado, con su hash por nombre.
    fn guardado(&self, p: &Paquete) -> PathBuf {
        self.temporal.join("comprobados").join(format!("{}.{}", p.id, p.version))
    }

    fn ejecutar(&self, argumentos: &[String], cancelado: Option<&dyn Fn() -> bool>) -> Result<u32, Fallo> {
        let mut hijo = Command::new(&self.ejecutable)
            .args(argumentos)
            .env("TEMP", &self.temporal)
            .env("TMP", &self.temporal)
            .current_dir(&self.temporal)
            .creation_flags(SIN_VENTANA)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Fallo::con(Clase::Definitivo, "winget_no_arranca", e.raw_os_error().unwrap_or(0).to_string()))?;
        loop {
            match hijo.try_wait() {
                Ok(Some(s)) => return Ok(s.code().unwrap_or(-1) as u32),
                Err(_) => return Err(Fallo::new(Clase::Incierto, "winget_codigo")),
                Ok(None) => {}
            }
            // Solo se cortan descargas. Una instalación empezada siempre termina.
            if cancelado.is_some_and(|c| c()) {
                let _ = hijo.kill();
                let _ = hijo.wait();
                return Err(Fallo::new(Clase::Cancelado, "cancelado"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Archivos que Windows cambiará o borrará en el próximo arranque, por estar en uso.
fn para_el_arranque() -> Vec<String> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_MULTI_SZ};
    let (clave, valor) = (w!(r"SYSTEM\CurrentControlSet\Control\Session Manager"), w!("PendingFileRenameOperations"));
    let mut b: Vec<u16> = vec![];
    for _ in 0..3 {
        let mut n = (b.len() * 2) as u32;
        let destino = (!b.is_empty()).then(|| b.as_mut_ptr().cast());
        let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, clave, valor, RRF_RT_REG_MULTI_SZ, None, destino, Some(&mut n)) };
        if r.is_ok() && destino.is_some() {
            b.truncate(n as usize / 2);
            // Van por parejas: origen y destino, vacío si se borra. Basta el origen.
            return b.split(|c| *c == 0).step_by(2).map(String::from_utf16_lossy).filter(|t| !t.is_empty()).collect();
        }
        if n == 0 {
            break;
        }
        b = vec![0; n as usize / 2 + 64];
    }
    vec![]
}

/// Lo que solo limpia carpetas temporales no obliga a reiniciar.
fn falta_reiniciar(antes: &[String], despues: &[String]) -> bool {
    despues.iter().filter(|d| !antes.contains(d)).map(|d| d.to_lowercase()).any(|d| !d.contains(r"\temp\") && !d.contains(r"\actualisalo-temporal-"))
}

fn validar(p: &Paquete) -> Result<(), Fallo> {
    p.valido().then_some(()).ok_or_else(|| Fallo::new(Clase::Definitivo, "paquete_no_valido"))
}

pub fn argumentos_descarga(p: &Paquete, carpeta: &Path, concretar: bool) -> Vec<String> {
    let mut a: Vec<String> = ["download", "--skip-dependencies", "--id", &p.id, "--version", &p.version, "--download-directory"].map(String::from).into();
    a.push(carpeta.to_string_lossy().into_owned());
    a.extend(COMUNES.map(String::from));
    for (opcion, valor) in [("--installer-type", &p.instalador), ("--architecture", &p.arquitectura)] {
        if let (true, Some(v)) = (concretar, valor) {
            a.extend([opcion.to_string(), v.clone()]);
        }
    }
    a
}

/// WinGet deja el instalador y su ficha, con el hash del catálogo.
fn leer_descarga(carpeta: &Path) -> Result<(PathBuf, String), Fallo> {
    let mal = || Fallo::new(Clase::Definitivo, "descarga_ilegible");
    let (mut ficha, mut instalador) = (None, None);
    for e in std::fs::read_dir(carpeta).map_err(|_| mal())?.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())) {
        let p = e.path();
        let hueco = if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("yaml")) { &mut ficha } else { &mut instalador };
        if hueco.replace(p).is_some() {
            return Err(mal());
        }
    }
    let texto = std::fs::read_to_string(ficha.ok_or_else(mal)?).map_err(|_| mal())?;
    Ok((instalador.ok_or_else(mal)?, hash_de_ficha(&texto).ok_or_else(mal)?))
}

/// El único `InstallerSha256` de la ficha. Si hubiera más de uno distinto, no se elige.
pub fn hash_de_ficha(texto: &str) -> Option<String> {
    let mut hashes = texto
        .lines()
        .skip_while(|l| l.trim_end() != "Installers:")
        .filter_map(|l| l.trim_start().trim_start_matches("- ").strip_prefix("InstallerSha256:"))
        .map(|h| h.trim().trim_matches(['\'', '"']).to_lowercase());
    let h = hashes.next().filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    hashes.all(|x| x == h).then_some(h)
}

/// Códigos de salida documentados. `None`: ha ido bien, quizá a falta de reiniciar.
pub fn traducir(codigo: u32) -> Option<Fallo> {
    use Clase::*;
    let (clase, texto) = match codigo {
        0 | 0x8A15_0109 | 0x8A15_010B => return None,
        0x8A15_0011 => (Definitivo, "hash_incorrecto"),
        0x8A15_0008 | 0x8A15_0086 | 0x8A15_0107 => (Temporal, "descarga_fallida"),
        c if crate::es_de_red(c) => (Temporal, "descarga_fallida"),
        0x8A15_0102 => (Ocupado, "otra_instalacion"),
        0x8A15_0101 | 0x8A15_0103 | 0x8A15_0111 => (Atencion, "app_en_uso"),
        0x8A15_010A => (Atencion, "reinicio_previo"),
        0x8A15_0105 => (Definitivo, "sin_espacio"),
        0x8A15_0104 | 0x8A15_0110 => (Definitivo, "dependencia_de_winget"),
        0x8A15_010C => (Definitivo, "rechazada_en_instalador"),
        0x8A15_010F => (Definitivo, "bloqueada_por_politica"),
        0x8A15_0010 | 0x8A15_0113 => (Definitivo, "winget_no_aplicable"),
        // Su ficha prohíbe actualizarla desde fuera.
        0x8A15_0114 => (Definitivo, "winget_no_actualiza"),
        0x8A15_0014 | 0x8A15_002B | 0x8A15_004F | 0x8A15_0061 | 0x8A15_010D | 0x8A15_010E => (Definitivo, "winget_ya_no_la_ofrece"),
        0x8A15_0056 => (Definitivo, "winget_prohibe_elevar"),
        c => return Some(Fallo::con(Definitivo, "instalador_error", format!("0x{c:08X}"))),
    };
    Some(Fallo::new(clase, texto))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const FICHA: &str = "PackageIdentifier: A.B\nIconSha256: 11\nInstallers:\n- Architecture: x64\n  InstallerSha256: E3B0607A092CE2604FBDAC027DB2C94915995E8E568EBD226F8C5493C2F61A80\n  InstallerUrl: https://x\n";

    #[test]
    fn hash_de_la_ficha() {
        assert_eq!(hash_de_ficha(FICHA).unwrap(), "e3b0607a092ce2604fbdac027db2c94915995e8e568ebd226f8c5493c2f61a80");
        assert_eq!(hash_de_ficha(&format!("{FICHA}- InstallerSha256: {}\n", "0".repeat(64))), None);
        assert_eq!(hash_de_ficha("Installers:\n  InstallerSha256: corto\n"), None);
        assert_eq!(hash_de_ficha(&format!("InstallerSha256: {}\n", "0".repeat(64))), None, "fuera de su sitio");
    }

    #[test]
    fn los_datos_van_como_argumentos_sueltos() {
        let p = Paquete { id: "A.B".into(), version: "1.0 (64)".into(), instalador: Some("msi".into()), arquitectura: None };
        let a = argumentos_descarga(&p, Path::new(r"C:\con espacios"), true);
        assert!(a.contains(&"1.0 (64)".to_string()) && a.contains(&r"C:\con espacios".to_string()));
        assert!(a.windows(2).any(|w| w == ["--installer-type", "msi"]));
        assert!(!argumentos_descarga(&p, Path::new("x"), false).contains(&"--installer-type".to_string()));
        for prohibido in ["--force", "--ignore-security-hash", "--override", "--custom", "--manifest", "--allow-reboot"] {
            assert!(!a.iter().any(|x| x == prohibido));
        }
    }

    #[test]
    fn detecta_que_falta_reiniciar() {
        let v = |t: &[&str]| t.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        let vieja = r"\??\C:\Program Files\App\vieja.dll";
        assert!(falta_reiniciar(&[], &v(&[vieja])));
        assert!(!falta_reiniciar(&v(&[vieja]), &v(&[vieja])), "ya estaba de antes");
        assert!(!falta_reiniciar(&[], &v(&[r"\??\C:\Users\x\AppData\Local\Temp\nsa1.tmp", r"\??\C:\ProgramData\ACTUALISALO-temporal-1\x.tmp"])));
        para_el_arranque();
    }

    #[test]
    fn codigos() {
        assert_eq!(traducir(0), None);
        assert_eq!(traducir(0x8A15_0109), None);
        assert_eq!(traducir(0x8A15_0102).unwrap().clase, Clase::Ocupado);
        assert_eq!(traducir(0x8A15_0011).unwrap().codigo, "hash_incorrecto");
        assert_eq!(traducir(0x8A15_0114).unwrap().codigo, "winget_no_actualiza");
        assert_eq!(traducir(0x8A15_0049).unwrap(), Fallo::con(Clase::Definitivo, "instalador_error", "0x8A150049"));
    }
}
