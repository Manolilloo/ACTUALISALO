//! Receta de Spotify con Spicetify: copia, actualizar, volver a personalizar, comprobar y, si algo
//! falla, dejar Spotify como lo hace su fabricante. Todo sin permisos de administrador.
//!
//! De Spicetify solo se usa su código de salida y cómo quedan los archivos, nunca su texto. La
//! excepción es `-v`, que escribe el número de versión y nada más.

use super::*;
use crate::proveedores::spicetify::{interpretar, paquete, Publicada, SERVIDOR};
use crate::red;
use crate::spicetify::*;
use std::io::{Error as ErrorIo, Read, Result as Io};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SIN_VENTANA: u32 = 0x0800_0000;
const MAXIMO: u64 = 200 << 20;
/// Lo que es del usuario. Lo demás de esa carpeta lo vuelve a crear Spicetify.
const SUYO: [&str; 4] = ["config-xpui.ini", "Themes", "Extensions", "CustomApps"];
const COPIAS: usize = 3;

/// Lo que toca el equipo. Las pruebas ponen lo suyo.
pub trait Acciones: Send + Sync {
    fn elevado(&self) -> bool;
    /// Código de salida. `Err` solo si no termina.
    fn spicetify(&self, argumentos: &[&str]) -> Result<i32, Aviso>;
    fn version(&self) -> Option<String>;
    fn abrir_spotify(&self);
    fn spotify_abierto(&self) -> bool;
    fn publicada(&self, version: &str) -> Result<Publicada, Aviso>;
    fn bajar(&self, version: &str, destino: &Path, cancelar: &Cancelacion, progreso: &dyn Fn(u64)) -> Result<(), Aviso>;
    fn extraer(&self, paquete: &Path, destino: &Path) -> bool;
}

#[derive(Clone, Debug)]
pub struct Plazos {
    /// Para que Spotify se abra y apunte su versión.
    pub abrir: Duration,
    /// Cuánto tiene que seguir abierto para darlo por bueno.
    pub asentar: Duration,
    pub pulso: Duration,
}

impl Default for Plazos {
    fn default() -> Self {
        Self { abrir: Duration::from_secs(60), asentar: Duration::from_secs(8), pulso: Duration::from_millis(500) }
    }
}

pub struct Receta {
    pub rutas: Rutas,
    /// Donde se guardan las copias de la configuración.
    pub copias: PathBuf,
    pub temporal: PathBuf,
    pub acciones: Box<dyn Acciones>,
    pub plazos: Plazos,
}

fn mal(codigo: &str) -> Error {
    Error::new(Clase::Definitivo, Aviso::new(codigo))
}

fn atencion<T>(codigo: &str) -> Result<T, Error> {
    Err(Error::new(Clase::Atencion, Aviso::new(codigo)))
}

impl Receta {
    pub fn del_equipo(copias: PathBuf, temporal: PathBuf) -> Self {
        let rutas = Rutas::del_equipo();
        Self { acciones: Box::new(Reales(rutas.clone())), rutas, copias, temporal, plazos: Plazos::default() }
    }

    /// ¿Hay una personalización que conservar? Si no se puede leer, se supone que sí.
    pub fn hace_falta(&self) -> bool {
        self.rutas.programa.is_some() && Configuracion::leer(&self.rutas.datos).map_or(true, |c| c.en_uso())
    }

    /// Todo lo que se puede saber antes de tocar nada.
    fn preparar(&self) -> Result<(), Error> {
        if self.rutas.programa.is_none() {
            return Err(mal("spicetify_ausente"));
        }
        if self.acciones.elevado() {
            return atencion("spicetify_elevado");
        }
        let c = Configuracion::leer(&self.rutas.datos).map_err(|_| mal("spicetify_configuracion"))?;
        if !self.rutas.es_el_spotify_de_siempre(&c) || !self.rutas.spotify.join("Spotify.exe").is_file() {
            return atencion("spicetify_otra_carpeta");
        }
        Ok(())
    }

    fn copiar(&self) -> Result<PathBuf, Error> {
        let destino = self.copias.join(format!("spicetify-{}", crate::util::ahora()));
        let hacer = || -> Io<()> {
            std::fs::create_dir_all(&destino)?;
            for nombre in SUYO {
                let origen = self.rutas.datos.join(nombre);
                if origen.is_dir() {
                    for a in archivos(&origen)? {
                        copiar_archivo(&origen.join(&a), &destino.join(nombre).join(&a))?;
                    }
                } else if origen.is_file() {
                    std::fs::copy(&origen, destino.join(nombre))?;
                }
            }
            Ok(())
        };
        hacer().map_err(|_| mal("spicetify_sin_copia"))?;
        self.quitar_copias_viejas();
        Ok(destino)
    }

    /// Solo borra las que ha hecho ACTUALISALO, y deja las últimas.
    fn quitar_copias_viejas(&self) {
        let numero = |p: &PathBuf| p.file_name()?.to_str()?.strip_prefix("spicetify-")?.parse::<i64>().ok();
        let mut v: Vec<_> = std::fs::read_dir(&self.copias).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| numero(p).is_some()).collect();
        v.sort_by_key(numero);
        for p in v.iter().rev().skip(COPIAS) {
            let _ = std::fs::remove_dir_all(p);
        }
    }

    fn estado(&self) -> Apariencia {
        estado(&self.rutas.apps()).unwrap_or(Apariencia::Vacio)
    }

    fn esperar(&self, listo: impl Fn() -> bool) -> bool {
        let fin = Instant::now() + self.plazos.abrir;
        loop {
            if listo() {
                return true;
            }
            if Instant::now() >= fin {
                return false;
            }
            std::thread::sleep(self.plazos.pulso);
        }
    }

    fn arranca(&self) -> bool {
        self.esperar(|| self.acciones.spotify_abierto()) && {
            std::thread::sleep(self.plazos.asentar);
            self.acciones.spotify_abierto()
        }
    }

    /// Vuelve a personalizar. `Ok(Some)`: no ha podido, pero Spotify ha quedado como el original.
    /// `Err`: hace falta que el usuario lo mire.
    fn aplicar(&self, abrir: bool, copia: &Path) -> Result<Option<Aviso>, Aviso> {
        let correr = |ordenes: &[&str]| {
            let mut a: Vec<&str> = if abrir { vec![] } else { vec!["-n"] };
            a.extend(ordenes);
            self.acciones.spicetify(&a)
        };
        let antes = huella(&self.rutas.apps());
        // Lo mismo que hace su propia actualización.
        let codigo = match self.estado() {
            Apariencia::Original | Apariencia::Mezclado => correr(&["backup", "apply"])?,
            Apariencia::Personalizado => correr(&["restore", "backup", "apply"])?,
            Apariencia::Vacio => -1,
        };
        let aplicada = codigo == 0 && self.estado() == Apariencia::Personalizado && self.rutas.apps().join(r"xpui\spicetify-config.json").is_file();
        if aplicada && (!abrir || self.arranca()) {
            return Ok(None);
        }
        let copia = copia.to_string_lossy().into_owned();
        // Spicetify se ha negado sin tocar nada: Spotify sigue con la personalización de antes.
        if self.estado() == Apariencia::Personalizado && antes.is_some() && huella(&self.rutas.apps()) == antes {
            if abrir && !self.acciones.spotify_abierto() {
                self.acciones.abrir_spotify();
            }
            if !abrir || self.arranca() {
                return Ok(Some(Aviso::con("spicetify_sin_cambios", copia)));
            }
        }
        if self.estado() != Apariencia::Original {
            correr(&["restore"])?;
        }
        // Spicetify lo reinicia al restaurar, pero no si ha fallado antes de tocarlo.
        if abrir && !self.acciones.spotify_abierto() {
            self.acciones.abrir_spotify();
        }
        match self.estado() == Apariencia::Original && (!abrir || self.arranca()) {
            true => Ok(Some(Aviso::con("spicetify_restaurado", copia))),
            false => Err(Aviso::con("spicetify_sin_restaurar", copia)),
        }
    }

    /// Spicetify toma la versión de lo que Spotify apunta al abrirse: hay que abrirlo una vez.
    fn abrir_una_vez(&self, version: &str) -> Result<(), Aviso> {
        if !self.acciones.spotify_abierto() {
            self.acciones.abrir_spotify();
        }
        if self.esperar(|| self.acciones.spotify_abierto() && self.rutas.ultima_abierta().as_deref() == Some(version)) {
            return Ok(());
        }
        match self.acciones.spotify_abierto() {
            true => Err(Aviso::new("spotify_sin_version")),
            false => Err(Aviso::new("spotify_no_arranca")),
        }
    }

    fn personalizar(&self, version: Option<&str>, copia: &Path, mut x: Instalacion) -> Instalacion {
        let r = match version {
            Some(v) if self.rutas.ultima_abierta().as_deref() != Some(v) => self.abrir_una_vez(v),
            _ => Ok(()),
        };
        match r.and_then(|_| self.aplicar(true, copia)) {
            Ok(a) => x.avisos.extend(a),
            Err(a) => x.atencion = Some(a),
        }
        x
    }

    fn instalar_spotify(&self, o: &Orden, dentro: &dyn Instalador, progreso: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        self.preparar()?;
        let copia = self.copiar()?;
        let x = dentro.instalar(o, progreso)?;
        // Si no ha cambiado, la personalización sigue donde estaba: lo cuenta la comprobación final.
        if conseguida(o, &dentro.real(o)) == Some(false) {
            return Ok(x);
        }
        Ok(self.personalizar(o.hasta.as_deref(), &copia, x))
    }

    fn descargado(&self, version: &str) -> PathBuf {
        self.temporal.join(paquete(version))
    }

    fn comprobar(&self, version: &str) -> Result<(), Error> {
        let p = self.acciones.publicada(version).map_err(de_red)?;
        let hash = p.hash.filter(|_| p.version == version).ok_or_else(|| mal("spicetify_sin_hash"))?;
        instalar::confianza::exigir(&self.descargado(version), &hash)?;
        Ok(())
    }

    fn actualizar_programa(&self, o: &Orden) -> Result<Instalacion, Error> {
        let version = version_de(o)?;
        self.preparar()?;
        // Otra vez, justo antes de usarlo.
        self.comprobar(version)?;
        let nuevo = self.temporal.join(format!("spicetify-{version}"));
        let _ = std::fs::remove_dir_all(&nuevo);
        std::fs::create_dir_all(&nuevo).map_err(|_| mal("sin_carpeta"))?;
        if !self.acciones.extraer(&self.descargado(version), &nuevo) || !nuevo.join("spicetify.exe").is_file() || !nuevo.join("jsHelper").is_dir() {
            return Err(mal("descarga_ilegible"));
        }
        let copia = self.copiar()?;
        let cambio = Cambio::hacer(&nuevo, &self.rutas.propia).map_err(|_| mal("spicetify_sin_cambiar"))?;
        if self.acciones.version().as_deref() != Some(version) {
            cambio.deshacer();
            return Err(mal("spicetify_sin_cambiar"));
        }
        cambio.confirmar();
        let mut x = Instalacion::default();
        // Si no estaba puesta, no es cosa de esta actualización: se ofrece aparte.
        if self.estado() == Apariencia::Personalizado {
            match self.aplicar(false, &copia) {
                Ok(a) => x.avisos.extend(a),
                Err(a) => x.atencion = Some(a),
            }
            if self.acciones.spotify_abierto() {
                x.avisos.push(Aviso::new("spicetify_reinicia_spotify"));
            }
        }
        Ok(x)
    }
}

fn version_de(o: &Orden) -> Result<&str, Error> {
    o.hasta.as_deref().filter(|v| version_valida(v)).ok_or_else(|| mal("paquete_no_valido"))
}

fn de_red(a: Aviso) -> Error {
    let clase = match a.codigo.as_str() {
        "cancelado" => Clase::Cancelado,
        "sin_red" => Clase::Temporal,
        _ => Clase::Definitivo,
    };
    Error::new(clase, a)
}

/// Las filas propias: el programa Spicetify y reparar la personalización.
impl Instalador for Receta {
    fn descargar(&self, o: &Orden, cancelar: &Cancelacion, progreso: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        self.preparar()?;
        if o.paquete == REPARAR {
            return Ok(vec![]);
        }
        let version = version_de(o)?;
        if o.paquete != PROGRAMA || !self.rutas.es_propia() {
            return Err(mal("no_instalable"));
        }
        std::fs::create_dir_all(&self.temporal).map_err(|_| mal("sin_carpeta"))?;
        let total = self.acciones.publicada(version).map_err(de_red)?.tamano.unwrap_or(0);
        let avance = |n: u64| {
            if total > 0 {
                progreso((n * 100 / total).min(100) as u8);
            }
        };
        self.acciones.bajar(version, &self.descargado(version), cancelar, &avance).map_err(de_red)?;
        self.comprobar(version)?;
        // Un ZIP no puede llevar firma.
        Ok(vec![Aviso::new("sin_firma")])
    }

    fn instalar(&self, o: &Orden, _: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        if o.paquete == PROGRAMA {
            return self.actualizar_programa(o);
        }
        self.preparar()?;
        let copia = self.copiar()?;
        let mut x = self.personalizar(o.hasta.as_deref(), &copia, Instalacion::default());
        // Aquí no hay nada más que salga bien: si no se ha podido, es un fallo.
        match x.avisos.pop() {
            Some(a) => Err(Error::new(Clase::Definitivo, a)),
            None => Ok(x),
        }
    }

    fn real(&self, o: &Orden) -> Real {
        if o.paquete == PROGRAMA {
            return self.acciones.version().map_or(Real::Desconocido, Real::Version);
        }
        match self.estado() {
            Apariencia::Personalizado => Real::Aplicada,
            Apariencia::Original | Apariencia::Mezclado => Real::SinAplicar,
            Apariencia::Vacio => Real::Desconocido,
        }
    }
}

/// WinGet, con la receta alrededor cuando toca Spotify y está personalizado.
pub struct ConSpicetify {
    pub dentro: Box<dyn Instalador>,
    pub receta: Receta,
}

impl ConSpicetify {
    fn toca(&self, o: &Orden) -> bool {
        o.paquete.eq_ignore_ascii_case(SPOTIFY_WINGET) && self.receta.hace_falta()
    }
}

impl Instalador for ConSpicetify {
    fn descargar(&self, o: &Orden, cancelar: &Cancelacion, progreso: &dyn Fn(u8)) -> Result<Vec<Aviso>, Error> {
        if self.toca(o) {
            self.receta.preparar()?;
        }
        self.dentro.descargar(o, cancelar, progreso)
    }
    fn instalar(&self, o: &Orden, progreso: &dyn Fn(u8)) -> Result<Instalacion, Error> {
        match self.toca(o) {
            true => self.receta.instalar_spotify(o, &*self.dentro, progreso),
            false => self.dentro.instalar(o, progreso),
        }
    }
    fn real(&self, o: &Orden) -> Real {
        self.dentro.real(o)
    }
}

// ---------- Archivos ----------

/// Cada archivo con su tamaño y su fecha: si no cambia, nadie lo ha tocado.
fn huella(carpeta: &Path) -> Option<Vec<(PathBuf, u64, std::time::SystemTime)>> {
    archivos(carpeta).ok()?.into_iter().map(|a| std::fs::metadata(carpeta.join(&a)).and_then(|m| Ok((a, m.len(), m.modified()?))).ok()).collect()
}

/// Rutas relativas de todos los archivos. No sigue enlaces: podrían salir de la carpeta.
fn archivos(carpeta: &Path) -> Io<Vec<PathBuf>> {
    let (mut v, mut pendientes) = (vec![], vec![PathBuf::new()]);
    while let Some(d) = pendientes.pop() {
        for e in std::fs::read_dir(carpeta.join(&d))? {
            let e = e?;
            let (tipo, ruta) = (e.file_type()?, d.join(e.file_name()));
            if tipo.is_dir() {
                pendientes.push(ruta);
            } else if tipo.is_file() {
                v.push(ruta);
            }
        }
    }
    v.sort();
    Ok(v)
}

fn copiar_archivo(de: &Path, a: &Path) -> Io<()> {
    std::fs::create_dir_all(a.parent().ok_or_else(|| ErrorIo::other("sin carpeta"))?)?;
    std::fs::copy(de, a).map(|_| ())
}

/// Pone los archivos nuevos encima, sin tocar los que no vienen en el paquete, y puede deshacerlo.
struct Cambio {
    destino: PathBuf,
    anterior: PathBuf,
    /// Ruta y si había uno antes.
    hechos: Vec<(PathBuf, bool)>,
}

impl Cambio {
    fn hacer(nuevo: &Path, destino: &Path) -> Io<Self> {
        let anterior = destino.join(".actualisalo-anterior");
        if anterior.exists() {
            std::fs::remove_dir_all(&anterior)?;
        }
        let mut c = Self { destino: destino.into(), anterior, hechos: vec![] };
        let r = archivos(nuevo).and_then(|v| v.into_iter().try_for_each(|a| c.poner(nuevo, a)));
        match r {
            Ok(()) => Ok(c),
            Err(e) => {
                c.deshacer();
                Err(e)
            }
        }
    }

    fn poner(&mut self, nuevo: &Path, a: PathBuf) -> Io<()> {
        let (sitio, guardado) = (self.destino.join(&a), self.anterior.join(&a));
        let habia = sitio.exists();
        if habia {
            std::fs::create_dir_all(guardado.parent().ok_or_else(|| ErrorIo::other("sin carpeta"))?)?;
            // Windows deja cambiar de nombre un programa abierto, pero no escribir en él.
            std::fs::rename(&sitio, &guardado)?;
        }
        let origen = nuevo.join(&a);
        self.hechos.push((a, habia));
        copiar_archivo(&origen, &sitio)
    }

    fn deshacer(self) {
        for (a, habia) in self.hechos.iter().rev() {
            let sitio = self.destino.join(a);
            let _ = std::fs::remove_file(&sitio);
            if *habia {
                let _ = std::fs::rename(self.anterior.join(a), &sitio);
            }
        }
        let _ = std::fs::remove_dir_all(&self.anterior);
    }

    fn confirmar(self) {
        let _ = std::fs::remove_dir_all(&self.anterior);
    }
}

// ---------- El equipo de verdad ----------

struct Reales(Rutas);

impl Reales {
    fn orden(&self) -> Option<Command> {
        let programa = self.0.programa.as_ref()?;
        let mut c = Command::new(programa);
        c.current_dir(programa.parent()?).creation_flags(SIN_VENTANA).stdin(Stdio::null()).stderr(Stdio::null());
        Some(c)
    }
}

impl Acciones for Reales {
    fn elevado(&self) -> bool {
        unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool()
    }

    fn spicetify(&self, argumentos: &[&str]) -> Result<i32, Aviso> {
        let Some(Ok(mut hijo)) = self.orden().map(|mut c| c.args(argumentos).stdout(Stdio::null()).spawn()) else { return Ok(-1) };
        esperar_a(&mut hijo, Duration::from_secs(300)).ok_or_else(|| Aviso::new("spicetify_colgado"))
    }

    fn version(&self) -> Option<String> {
        let mut hijo = self.orden()?.arg("-v").stdout(Stdio::piped()).spawn().ok()?;
        let salida = hijo.stdout.take()?;
        if esperar_a(&mut hijo, Duration::from_secs(15)) != Some(0) {
            let _ = hijo.kill();
            return None;
        }
        let mut t = String::new();
        salida.take(64).read_to_string(&mut t).ok()?;
        Some(t.trim().to_string()).filter(|v| version_valida(v))
    }

    fn abrir_spotify(&self) {
        let _ = Command::new(self.0.spotify.join("Spotify.exe")).current_dir(&self.0.spotify).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }

    fn spotify_abierto(&self) -> bool {
        previo::abierto_en(&self.0.spotify)
    }

    fn publicada(&self, version: &str) -> Result<Publicada, Aviso> {
        let datos = red::pedir(SERVIDOR, 443, &format!("/repos/spicetify/cli/releases/tags/v{version}"))?;
        interpretar(&datos).ok_or_else(|| Aviso::new("spicetify_no_reconocida"))
    }

    fn bajar(&self, version: &str, destino: &Path, cancelar: &Cancelacion, progreso: &dyn Fn(u64)) -> Result<(), Aviso> {
        let ruta = format!("/spicetify/cli/releases/download/v{version}/{}", paquete(version));
        red::bajar("github.com", &ruta, destino, MAXIMO, &|| cancelar.cancelado(), progreso)
    }

    /// El `tar` de Windows, que también abre ZIP y no deja salirse de la carpeta.
    fn extraer(&self, paquete: &Path, destino: &Path) -> bool {
        let mut b = [0u16; 260];
        let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut b)) } as usize;
        let tar = PathBuf::from(String::from_utf16_lossy(&b[..n.min(b.len())])).join("tar.exe");
        let hijo = Command::new(tar).arg("-xf").arg(paquete).arg("-C").arg(destino).creation_flags(SIN_VENTANA).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        hijo.is_ok_and(|mut h| esperar_a(&mut h, Duration::from_secs(120)) == Some(0))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    struct Carpeta(PathBuf);
    impl Drop for Carpeta {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn carpeta(nombre: &str, contenido: &[(&str, &str)]) -> Carpeta {
        let p = std::env::temp_dir().join(format!("actualisalo-cambio-{}-{nombre}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        for (a, t) in contenido {
            std::fs::create_dir_all(p.join(a).parent().unwrap()).unwrap();
            std::fs::write(p.join(a), t).unwrap();
        }
        Carpeta(p)
    }
    fn contenido(p: &Path) -> Vec<(String, String)> {
        archivos(p).unwrap().into_iter().map(|a| (a.to_string_lossy().replace('\\', "/"), std::fs::read_to_string(p.join(&a)).unwrap())).collect()
    }

    #[test]
    fn cambia_lo_suyo_y_se_puede_deshacer() {
        let antes = [("Themes/mio/user.css", "mio"), ("jsHelper/a.js", "1"), ("spicetify.exe", "1")];
        let nuevo = carpeta("nuevo", &[("spicetify.exe", "2"), ("jsHelper/a.js", "2"), ("jsHelper/b.js", "2")]);
        let d = carpeta("deshacer", &antes);
        let original = contenido(&d.0);
        Cambio::hacer(&nuevo.0, &d.0).unwrap().deshacer();
        assert_eq!(contenido(&d.0), original);
        Cambio::hacer(&nuevo.0, &d.0).unwrap().confirmar();
        let v = contenido(&d.0);
        assert!(v.contains(&("Themes/mio/user.css".into(), "mio".into())), "lo del usuario no se toca");
        assert_eq!(v.iter().filter(|(_, t)| t == "2").count(), 3);
        assert_eq!(v.len(), 4, "no deja restos");
    }

    /// Un archivo que no se puede sustituir a mitad deja todo como estaba.
    #[test]
    fn un_cambio_a_medias_se_deshace_solo() {
        use std::os::windows::fs::OpenOptionsExt;
        let nuevo = carpeta("nuevo2", &[("a.txt", "2"), ("b.txt", "2"), ("c/d.txt", "2")]);
        let d = carpeta("medias", &[("a.txt", "1"), ("b.txt", "1"), ("c/d.txt", "1")]);
        let original = contenido(&d.0);
        // Abierto sin permitir que se le cambie el nombre.
        let bloqueado = std::fs::OpenOptions::new().read(true).share_mode(1).open(d.0.join("b.txt")).unwrap();
        assert!(Cambio::hacer(&nuevo.0, &d.0).is_err());
        drop(bloqueado);
        assert_eq!(contenido(&d.0), original);
    }
}
