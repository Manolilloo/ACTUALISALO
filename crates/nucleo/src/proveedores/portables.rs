//! Programas portables conocidos, solo en la carpeta que indica el usuario. Mira el nombre y la versión
//! del archivo, sin ejecutarlo, y los compara con el catálogo de WinGet. Solo avisa: no los sustituye.

use super::*;
use crate::version::{leer, Lectura, Version};
use std::cmp::Ordering as Orden;
use std::path::Path;

pub const ID: &str = "portables";
/// Niveles de carpetas y archivos que se miran como mucho.
const NIVELES: usize = 3;
const MAXIMO: usize = 5000;

pub struct Conocido {
    /// Identificador en el catálogo de WinGet.
    pub id: &'static str,
    pub nombre: &'static str,
    /// Nombres exactos del programa, en minúsculas y sin `.exe`.
    archivos: &'static [&'static str],
    /// Su archivo lleva la versión detrás: `rufus-4.16p.exe`, `GPU-Z.2.72.0.exe`.
    con_version: bool,
    /// Su archivo separa las dos cifras del segundo número: la 3.02.1 lleva `3.0.2.1`.
    cifras_sueltas: bool,
    pub pagina: &'static str,
}

/// Solo los que numeran igual el archivo y el catálogo, o se sabe cómo compararlos.
pub const CONOCIDOS: [Conocido; 8] = [
    Conocido { id: "Rufus.Rufus", nombre: "Rufus", archivos: &["rufus"], con_version: true, cifras_sueltas: false, pagina: "https://rufus.ie/" },
    Conocido { id: "CPUID.CPU-Z", nombre: "CPU-Z", archivos: &["cpuz", "cpuz_x64", "cpuz_x32"], con_version: false, cifras_sueltas: true, pagina: "https://www.cpuid.com/softwares/cpu-z.html" },
    Conocido { id: "TechPowerUp.GPU-Z", nombre: "GPU-Z", archivos: &["gpu-z"], con_version: true, cifras_sueltas: false, pagina: "https://www.techpowerup.com/gpuz/" },
    Conocido { id: "REALiX.HWiNFO", nombre: "HWiNFO", archivos: &["hwinfo64", "hwinfo32"], con_version: false, cifras_sueltas: false, pagina: "https://www.hwinfo.com/download/" },
    Conocido { id: "CrystalDewWorld.CrystalDiskInfo", nombre: "CrystalDiskInfo", archivos: &["diskinfo64", "diskinfo32"], con_version: false, cifras_sueltas: false, pagina: "https://crystalmark.info/en/software/crystaldiskinfo/" },
    Conocido { id: "CrystalDewWorld.CrystalDiskMark", nombre: "CrystalDiskMark", archivos: &["diskmark64", "diskmark32"], con_version: false, cifras_sueltas: false, pagina: "https://crystalmark.info/en/software/crystaldiskmark/" },
    Conocido { id: "Microsoft.Sysinternals.ProcessExplorer", nombre: "Process Explorer", archivos: &["procexp", "procexp64"], con_version: false, cifras_sueltas: false, pagina: "https://learn.microsoft.com/en-us/sysinternals/downloads/process-explorer" },
    Conocido { id: "WinDirStat.WinDirStat", nombre: "WinDirStat", archivos: &["windirstat"], con_version: false, cifras_sueltas: false, pagina: "https://github.com/windirstat/windirstat/releases/" },
];

/// Versión que tiene el catálogo de cada identificador pedido.
pub type Catalogo<'a> = &'a dyn Fn(&[&str]) -> Result<Vec<(String, String)>, Aviso>;

pub struct Portables {
    /// Tal como lo escribió el usuario. Vacío: no se usa.
    pub carpeta: String,
}

/// Una carpeta de este equipo, nunca de red ni un disco entero.
pub fn carpeta_valida(texto: &str) -> Option<PathBuf> {
    crate::util::ruta_local(texto).filter(|p| p.components().count() > 2)
}

/// Dónde está uno de los conocidos, para sacar su icono.
pub fn archivo(id: &str, carpeta: &str) -> Option<PathBuf> {
    let c = CONOCIDOS.iter().find(|c| c.id == id)?;
    programas(&carpeta_valida(carpeta)?, &Cancelacion::default()).0.into_iter().find(|a| c.es_suyo(a))
}

impl Proveedor for Portables {
    fn ficha(&self) -> Ficha {
        Ficha {
            id: ID,
            nombre: "Portables",
            detecta: true,
            descarga: false,
            instala: false,
            elige_canal: false,
            abre_app: None,
            requiere_admin_para_buscar: false,
            limite: Duration::from_secs(60),
        }
    }

    /// No están en el inventario: solo se miran en su carpeta.
    fn le_corresponde(&self, _: &Instalado) -> bool {
        false
    }

    /// Sustituir un portable no cambia nada de lo instalado: hay que volver a mirar cada vez.
    fn reutilizable(&self) -> bool {
        false
    }

    fn consultar(&self, _: &[Instalado], cancelar: &Cancelacion) -> Result<Respuesta, Fallo> {
        let clases = winget::Clases::default();
        self.consultar_con(cancelar, &crate::util::version_de_archivo, &|ids| winget::versiones_del_catalogo(&clases, ids).map_err(|e| winget::explicar(&e)))
    }
}

impl Portables {
    pub fn consultar_con(&self, cancelar: &Cancelacion, version: &dyn Fn(&Path) -> Option<String>, catalogo: Catalogo) -> Result<Respuesta, Fallo> {
        if self.carpeta.trim().is_empty() {
            return Err(Fallo::NoAplica);
        }
        let carpeta = carpeta_valida(&self.carpeta).filter(|c| c.is_dir()).ok_or_else(|| Aviso::con("portables_sin_carpeta", self.carpeta.trim()))?;
        let mut r = Respuesta::default();
        let (archivos, entera) = programas(&carpeta, cancelar);
        if cancelar.cancelado() {
            return Err(Aviso::new("cancelado").into());
        }
        if !entera {
            r.avisos.push(Aviso::new("portables_a_medias"));
        }
        let vistos: Vec<(&Conocido, Option<String>)> = CONOCIDOS
            .iter()
            .filter_map(|c| {
                let suyos = archivos.iter().filter(|a| c.es_suyo(a));
                // De varias copias cuenta la más nueva.
                suyos.map(|a| version(a)).max_by_key(|v| v.as_deref().and_then(|v| c.partes(v))).map(|v| (c, v))
            })
            .collect();
        if vistos.is_empty() {
            r.avisos.push(Aviso::new("portables_ninguno"));
            return Ok(r);
        }
        let ultimas = catalogo(&vistos.iter().map(|(c, _)| c.id).collect::<Vec<_>>())?;
        for (c, instalada) in &vistos {
            let ultima = ultimas.iter().find(|(id, _)| id.eq_ignore_ascii_case(c.id)).map(|(_, v)| v.clone());
            match c.comparar(instalada.as_deref(), ultima.as_deref()) {
                Some(Orden::Less) => r.candidatos.push(candidato(c, instalada.clone(), ultima, true)),
                Some(_) => {}
                None => r.candidatos.push(candidato(c, instalada.clone(), ultima, false)),
            }
        }
        r.avisos.push(Aviso::con("portables_vistos", vistos.iter().map(|(c, _)| c.nombre).collect::<Vec<_>>().join(", ")));
        Ok(r)
    }
}

impl Conocido {
    fn es_suyo(&self, archivo: &Path) -> bool {
        let nombre = archivo.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.archivos.iter().any(|a| {
            nombre == *a
                || self.con_version
                    && nombre.strip_prefix(a).is_some_and(|cola| {
                        let cola = cola.trim_start_matches(['-', '.', '_', ' ']);
                        cola.starts_with(|c: char| c.is_ascii_digit()) && cola.bytes().all(|b| b.is_ascii_digit() || b"._-px".contains(&b))
                    })
        })
    }

    fn partes(&self, v: &str) -> Option<Vec<u64>> {
        let Lectura::Exacta(Version { partes, .. }) = leer(v) else { return None };
        let segundo = v.trim().split('.').nth(1).unwrap_or_default();
        if self.cifras_sueltas && segundo.len() == 2 && segundo.bytes().all(|b| b.is_ascii_digit()) {
            let cifras = segundo.bytes().map(|b| u64::from(b - b'0'));
            return Some(partes.iter().take(1).copied().chain(cifras).chain(partes.iter().skip(2).copied()).collect());
        }
        Some(partes)
    }

    /// El archivo suele llevar más números que el catálogo: `4.16.2285.0` es la 4.16.
    fn comparar(&self, archivo: Option<&str>, catalogo: Option<&str>) -> Option<Orden> {
        let (a, c) = (self.partes(archivo?)?, self.partes(catalogo?)?);
        let a: Vec<u64> = a.into_iter().chain(std::iter::repeat(0)).take(c.len()).collect();
        Some(a.cmp(&c))
    }
}

/// Los `.exe` de la carpeta y de las que tiene dentro. `false` si había demasiado que mirar. No sigue
/// enlaces.
fn programas(carpeta: &Path, cancelar: &Cancelacion) -> (Vec<PathBuf>, bool) {
    let (mut v, mut pendientes, mut vistos) = (vec![], vec![(carpeta.to_path_buf(), 1)], 0);
    while let Some((d, nivel)) = pendientes.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            vistos += 1;
            if vistos > MAXIMO || cancelar.cancelado() {
                return (v, false);
            }
            let (Ok(tipo), ruta) = (e.file_type(), e.path()) else { continue };
            if tipo.is_dir() && nivel < NIVELES {
                pendientes.push((ruta, nivel + 1));
            } else if tipo.is_file() && ruta.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                v.push(ruta);
            }
        }
    }
    (v, true)
}

fn candidato(c: &Conocido, instalada: Option<String>, ultima: Option<String>, segura: bool) -> Candidato {
    Candidato {
        id: c.id.into(),
        // Con otro nombre, para que no se confunda con uno instalado.
        nombre: format!("{} portable", c.nombre),
        fabricante: None,
        clave_instalado: None,
        codigos: vec![],
        familias: vec![],
        version_instalada: instalada,
        version_disponible: ultima.filter(|_| segura),
        ofrecida: true,
        // Si no se ha podido comparar, sin versión disponible la fila sale como dudosa.
        decide_el_proveedor: segura,
        tipo: Tipo::Programa,
        categoria: Categoria::Manual,
        salto_de_rama: false,
        accion: Accion::Ninguna,
        ancla: None,
        avisos: vec![Aviso::new("portables_a_mano")],
        detalle: Detalle { novedades_url: Some(c.pagina.into()), metodo: Some("a_mano".into()), ..Default::default() },
    }
}
