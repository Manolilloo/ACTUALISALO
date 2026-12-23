//! Programas que el usuario ha unido a mano con un proyecto de GitHub. Pregunta por su última versión
//! publicada. Si trae un instalador claro para este equipo y GitHub publica su huella, se puede
//! actualizar con el botón; si no, solo avisa.

use super::*;
use crate::politicas::Enlace;
use crate::red;

/// La misma elección que hará el auxiliar al descargar. Se comparte el archivo, no la biblioteca:
/// buscar no depende de nada que instale.
#[path = "../../../instalar/src/eleccion.rs"]
pub mod eleccion;

pub struct Github {
    pub enlaces: Vec<Enlace>,
    /// Carpeta donde se guarda la última respuesta buena de cada proyecto.
    pub copias: std::path::PathBuf,
}

#[derive(Debug, PartialEq)]
pub struct Version {
    pub version: String,
    pub enlace: Option<String>,
    pub fecha: Option<i64>,
    /// Lo que pasa con su instalador: el archivo elegido o el código de por qué no hay.
    pub instalador: Result<eleccion::Archivo, &'static str>,
}

/// Una clave de MSI es su código de producto: `hklm64:{…}`.
pub fn es_msi(clave: &str) -> bool {
    clave.split_once(':').is_some_and(|(_, c)| c.len() == 38 && c.starts_with('{') && c.ends_with('}'))
}

impl Proveedor for Github {
    fn ficha(&self) -> Ficha {
        Ficha {
            id: "github",
            nombre: "GitHub",
            detecta: true,
            descarga: false,
            instala: false,
            elige_canal: false,
            abre_app: None,
            requiere_admin_para_buscar: false,
            limite: Duration::from_secs(30),
        }
    }

    fn le_corresponde(&self, i: &Instalado) -> bool {
        self.enlaces.iter().any(|e| e.clave == i.clave)
    }

    fn consultar(&self, inventario: &[Instalado], cancelar: &Cancelacion) -> Result<Respuesta, Fallo> {
        let pedir = |proyecto: &str| {
            let copia = self.copias.join(format!("github-{}.json", proyecto.replace('/', "-")));
            super::spicetify::con_copia_si(&copia, red::pedir("api.github.com", 443, &ruta(proyecto)).map_err(limite), |d| interpretar(d).is_some())
        };
        self.consultar_con(inventario, cancelar, &pedir)
    }
}

impl Github {
    pub fn consultar_con(&self, inventario: &[Instalado], cancelar: &Cancelacion, pedir: &dyn Fn(&str) -> Result<Vec<u8>, Aviso>) -> Result<Respuesta, Fallo> {
        let suyos: Vec<_> = self.enlaces.iter().filter_map(|e| inventario.iter().find(|i| i.clave == e.clave).map(|i| (e, i))).collect();
        if suyos.is_empty() {
            return Err(Fallo::NoAplica);
        }
        let mut r = Respuesta::default();
        for (e, i) in suyos {
            if cancelar.cancelado() {
                return Err(Aviso::new("cancelado").into());
            }
            match pedir(&e.github).map(|d| interpretar_para(&d, &e.github, Some(es_msi(&i.clave)))) {
                Ok(Some(v)) => r.candidatos.push(candidato(e, i, v)),
                Ok(None) => r.avisos.push(Aviso::con("github_sin_versiones", e.github.clone())),
                // Uno que falla no estropea los demás: ese queda sin comprobar.
                Err(a) => r.avisos.push(Aviso::con("enlaces_sin_comprobar", format!("{}: {}", e.github, crate::textos::aviso(&a)))),
            }
        }
        Ok(r)
    }
}

/// GitHub contesta 403 o 429 cuando se pasa de 60 consultas por hora desde la misma red.
pub fn limite(a: Aviso) -> Aviso {
    let tope = a.codigo == "respuesta_http" && a.datos.first().is_some_and(|c| c == "403" || c == "429");
    if tope { Aviso::new("github_limite") } else { a }
}

pub fn ruta(proyecto: &str) -> String {
    format!("/repos/{proyecto}/releases/latest")
}

/// «https://github.com/autor/proyecto/releases» o «autor/proyecto» → «autor/proyecto».
pub fn proyecto(texto: &str) -> Option<String> {
    let t = texto.trim().trim_end_matches('/');
    let t = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).unwrap_or(t);
    let t = t.strip_prefix("www.").unwrap_or(t);
    let t = t.strip_prefix("github.com/").unwrap_or(t);
    let mut partes = t.split('/');
    let (autor, nombre) = (partes.next()?, partes.next()?.trim_end_matches(".git"));
    let vale = |p: &str| !p.is_empty() && p.len() <= 100 && !p.starts_with('.') && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    (vale(autor) && vale(nombre)).then(|| format!("{autor}/{nombre}"))
}

/// La última versión publicada, sin borradores ni pruebas. `v1.2.3`, `release-1.2.3` → `1.2.3`.
pub fn interpretar(json: &[u8]) -> Option<Version> {
    interpretar_para(json, "", None)
}

/// Igual, eligiendo además su instalador para el proyecto `proyecto`.
pub fn interpretar_para(json: &[u8], proyecto: &str, msi: Option<bool>) -> Option<Version> {
    let j: serde_json::Value = serde_json::from_slice(json).ok()?;
    let version = eleccion::version_publicada(&j)?;
    let instalador = eleccion::elegir(&j, proyecto, msi);
    let enlace = j["html_url"].as_str().filter(|u| u.starts_with("https://github.com/") && crate::abrir::enlace_valido(u)).map(String::from);
    let fecha = j["published_at"].as_str().and_then(crate::util::unix_de_iso);
    Some(Version { version, enlace, fecha, instalador })
}

fn candidato(e: &Enlace, i: &Instalado, v: Version) -> Candidato {
    let (accion, categoria, aviso, metodo) = match &v.instalador {
        Ok(a) => (Accion::Actualizar, Categoria::Recomendada, Aviso::con("github_instalable", a.nombre.clone()), if a.msi { "github_msi" } else { "github_exe" }),
        Err(codigo) => (Accion::Ninguna, Categoria::Manual, Aviso::new(codigo), "a_mano"),
    };
    Candidato {
        id: e.github.clone(),
        nombre: i.nombre.clone(),
        fabricante: i.fabricante.clone(),
        clave_instalado: Some(i.clave.clone()),
        codigos: vec![],
        familias: vec![],
        version_instalada: i.version.clone(),
        ofrecida: crate::version::la_ofrece(i.version.as_deref(), Some(&v.version)),
        version_disponible: Some(v.version),
        decide_el_proveedor: false,
        tipo: Tipo::Programa,
        categoria,
        salto_de_rama: false,
        accion,
        ancla: None,
        avisos: vec![aviso],
        detalle: Detalle {
            novedades_url: v.enlace.or_else(|| Some(format!("https://github.com/{}/releases", e.github))),
            fecha: v.fecha,
            tamano: v.instalador.as_ref().ok().map(|a| a.tamano),
            metodo: Some(metodo.into()),
            ..Default::default()
        },
    }
}
