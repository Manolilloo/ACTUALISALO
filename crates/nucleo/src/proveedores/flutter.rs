//! Flutter, con la lista de versiones que publica Google en JSON. Solo consulta, y no envía nada del
//! equipo: se pide la lista entera y se compara aquí.

use super::*;
use crate::flutter::*;
use crate::red;
use crate::version::{leer, Lectura};

pub const SERVIDOR: &str = "storage.googleapis.com";
pub const LISTA: &str = "/flutter_infra_release/releases/releases_windows.json";
const NOVEDADES: &str = "https://docs.flutter.dev/release/release-notes";

pub struct Flutter {
    pub raiz: Option<PathBuf>,
}

impl Default for Flutter {
    fn default() -> Self {
        Self { raiz: localizar() }
    }
}

#[derive(Debug, PartialEq)]
pub struct Publicadas {
    pub estable: String,
    pub fecha: Option<i64>,
    /// Revisiones de todas las versiones estables.
    pub revisiones: Vec<String>,
}

impl Proveedor for Flutter {
    fn ficha(&self) -> super::Ficha {
        super::Ficha {
            id: ID,
            nombre: "Flutter",
            detecta: true,
            descarga: true,
            instala: true,
            elige_canal: false,
            abre_app: None,
            requiere_admin_para_buscar: false,
            limite: Duration::from_secs(30),
        }
    }

    fn le_corresponde(&self, i: &Instalado) -> bool {
        i.clave == CLAVE
    }

    fn consultar(&self, inventario: &[Instalado], _: &Cancelacion) -> Result<Respuesta, Fallo> {
        self.consultar_con(inventario, &|servidor, ruta| red::pedir(servidor, 443, ruta))
    }
}

impl Flutter {
    pub fn consultar_con(&self, inventario: &[Instalado], pedir: nvidia::Pedir) -> Result<Respuesta, Fallo> {
        if !inventario.iter().any(|i| self.le_corresponde(i)) {
            return Err(Fallo::NoAplica);
        }
        // Recién descargado no tiene ficha hasta que se usa por primera vez.
        let ficha = self.raiz.as_deref().and_then(crate::flutter::Ficha::leer).ok_or_else(|| Aviso::new("flutter_sin_ficha"))?;
        if !ficha.es_la_estable_oficial() {
            return Err(Aviso::con("flutter_otro_canal", ficha.canal).into());
        }
        let p = interpretar(&pedir(SERVIDOR, LISTA)?).ok_or_else(|| Aviso::new("flutter_no_reconocida"))?;
        let (Lectura::Exacta(a), Lectura::Exacta(b)) = (leer(&ficha.version), leer(&p.estable)) else {
            return Err(Aviso::new("flutter_no_reconocida").into());
        };
        // Solo el último número es una corrección. Lo demás trae cambios que pueden romper proyectos.
        let misma_rama = a.partes.len() == 3 && a.partes[..2] == b.partes[..2];
        let oficial = p.revisiones.contains(&ficha.revision);
        Ok(Respuesta {
            candidatos: vec![Candidato {
                id: SDK.into(),
                nombre: "Flutter".into(),
                fabricante: Some("Google".into()),
                clave_instalado: Some(CLAVE.into()),
                codigos: vec![],
                familias: vec![],
                ofrecida: a.partes < b.partes,
                version_instalada: Some(ficha.version),
                version_disponible: Some(p.estable),
                decide_el_proveedor: true,
                tipo: Tipo::Programa,
                categoria: Categoria::Recomendada,
                salto_de_rama: !misma_rama,
                accion: if oficial { Accion::Actualizar } else { Accion::Ninguna },
                ancla: None,
                avisos: if oficial { vec![] } else { vec![Aviso::new("flutter_propio")] },
                detalle: Detalle {
                    fecha: p.fecha,
                    novedades_url: Some(NOVEDADES.into()),
                    metodo: Some(ID.into()),
                    compatible: Some(true),
                    requiere_admin: Some(false),
                    requiere_reinicio: Some(false),
                    ..Default::default()
                },
            }],
            ..Default::default()
        })
    }
}

pub fn interpretar(json: &[u8]) -> Option<Publicadas> {
    let j: serde_json::Value = serde_json::from_slice(json).ok()?;
    let actual = j["current_release"]["stable"].as_str()?;
    let estables: Vec<_> = j["releases"].as_array()?.iter().filter(|r| r["channel"] == "stable").collect();
    let r = estables.iter().find(|r| r["hash"] == actual)?;
    Some(Publicadas {
        estable: r["version"].as_str().filter(|v| crate::version::tres_cifras(v))?.into(),
        fecha: r["release_date"].as_str().and_then(crate::util::unix_de_iso),
        revisiones: estables.iter().filter_map(|r| r["hash"].as_str()).filter(|h| h.len() == 40).map(String::from).collect(),
    })
}
