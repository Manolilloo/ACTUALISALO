//! Spicetify, que personaliza Spotify. Pregunta a GitHub por su última versión y hasta qué Spotify
//! declara funcionar, y mira si la personalización sigue puesta. Solo consulta.
//!
//! La compatibilidad está en las notas de cada versión, que son texto. Se acepta un único formato
//! exacto; con cualquier otro queda «sin confirmar» y Spotify no se marca.

use super::*;
use crate::red;
use crate::spicetify::*;
use crate::version::{comparar, leer, Comparacion, Lectura};

pub const SERVIDOR: &str = "api.github.com";
pub const ULTIMA: &str = "/repos/spicetify/cli/releases/latest";

pub struct Spicetify {
    pub rutas: Rutas,
}

impl Default for Spicetify {
    fn default() -> Self {
        Self { rutas: Rutas::del_equipo() }
    }
}

#[derive(Debug, PartialEq)]
pub struct Publicada {
    pub version: String,
    pub fecha: Option<i64>,
    pub enlace: Option<String>,
    pub tamano: Option<u64>,
    /// SHA-256 del paquete para Windows de 64 bits.
    pub hash: Option<String>,
    /// Última versión de Spotify para Windows que declara.
    pub hasta: Option<String>,
}

impl Proveedor for Spicetify {
    fn ficha(&self) -> Ficha {
        Ficha {
            id: ID,
            nombre: "Spicetify",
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
        let copia = crate::datos::carpeta().join("spicetify-github.json");
        self.consultar_con(inventario, &|servidor, ruta| con_copia(&copia, red::pedir(servidor, 443, ruta)))
    }

    /// Reparar la personalización no cambia nada de lo instalado, pero sí lo que hay que contestar.
    fn variante(&self) -> &'static str {
        match estado(&self.rutas.apps()) {
            Ok(Apariencia::Personalizado) => "personalizado",
            Ok(_) => "sin-personalizar",
            Err(_) => "sin-spotify",
        }
    }
}

impl Spicetify {
    pub fn consultar_con(&self, inventario: &[Instalado], pedir: nvidia::Pedir) -> Result<Respuesta, Fallo> {
        if !inventario.iter().any(|i| self.le_corresponde(i)) {
            return Err(Fallo::NoAplica);
        }
        let configuracion = Configuracion::leer(&self.rutas.datos).map_err(|_| Aviso::new("spicetify_configuracion"))?;
        if !configuracion.en_uso() {
            // Está, pero Spotify no está personalizado: no hay nada que proteger ni versión que leer.
            return Ok(Respuesta { personalizacion: Some(Personalizacion::SinUsar), ..Default::default() });
        }
        let ultima = interpretar(&pedir(SERVIDOR, ULTIMA)?).ok_or_else(|| Aviso::new("spicetify_no_reconocida"))?;

        // Si lo puso WinGet, su versión está en el registro y lo actualiza WinGet.
        let de_winget = inventario.iter().find(|i| i.codigo.as_deref().is_some_and(|c| c.starts_with("spicetify.spicetify_")));
        let instalada = de_winget.and_then(|i| i.version.clone()).or_else(|| configuracion.con.clone());
        let orden = match (instalada.as_deref().map(leer), leer(&ultima.version)) {
            (Some(Lectura::Exacta(a)), Lectura::Exacta(b)) => comparar(&a, &b, ""),
            _ => Comparacion::NoComparable,
        };
        let mut r = Respuesta::default();
        if self.rutas.es_propia() {
            r.candidatos.push(programa(&ultima, instalada.clone(), orden));
        } else {
            r.comprobados.push(CLAVE.into());
            if de_winget.is_none() {
                r.avisos.push(Aviso::new("spicetify_otro_gestor"));
            }
        }

        let personalizacion = match (&ultima.hasta, orden) {
            (None, _) | (_, Comparacion::NoComparable) => Personalizacion::SinConfirmar(Aviso::new("spicetify_sin_confirmar")),
            (Some(v), Comparacion::Igual | Comparacion::InstaladaMasNueva) => Personalizacion::Hasta { version: v.clone(), antes: None },
            // Las notas hablan de la última: primero hay que tenerla.
            (Some(v), Comparacion::HayNueva | Comparacion::SaltoDeRama) => {
                let antes = if self.rutas.es_propia() { format!("{ID}:{PROGRAMA}") } else { "winget:Spicetify.Spicetify".into() };
                Personalizacion::Hasta { version: v.clone(), antes: Some(antes) }
            }
        };
        if let Some(c) = self.reparar(inventario, &configuracion, &personalizacion) {
            r.candidatos.push(c);
        }
        r.personalizacion = Some(personalizacion);
        Ok(r)
    }

    /// Spotify se ha actualizado solo y ha perdido la personalización.
    fn reparar(&self, inventario: &[Instalado], c: &Configuracion, p: &Personalizacion) -> Option<Candidato> {
        let version = inventario.iter().find(|i| es_spotify_de_escritorio(i))?.version.clone()?;
        let perdida = matches!(estado(&self.rutas.apps()), Ok(Apariencia::Original | Apariencia::Mezclado));
        // Con la misma versión, la ha quitado el usuario con `spicetify restore`: no se le insiste.
        if !perdida || c.aplicada_a.as_ref() == Some(&version) || !self.rutas.es_el_spotify_de_siempre(c) {
            return None;
        }
        let aviso = match p {
            Personalizacion::Hasta { version: hasta, .. } if !cabe(&version, hasta) => Some(Aviso::con("spicetify_incompatible", hasta.clone())),
            Personalizacion::Hasta { antes, .. } => antes.as_ref().map(|a| Aviso::con(PRIMERO, a.clone())),
            Personalizacion::SinConfirmar(a) => Some(a.clone()),
            Personalizacion::SinUsar => None,
        };
        let segura = aviso.as_ref().is_none_or(|a| a.codigo == PRIMERO);
        Some(Candidato {
            id: REPARAR.into(),
            nombre: crate::textos::t("spicetify.reparar").into(),
            version_instalada: c.aplicada_a.clone(),
            version_disponible: Some(version),
            ofrecida: true,
            decide_el_proveedor: true,
            // Lo opcional no se marca solo.
            categoria: if segura { Categoria::Recomendada } else { Categoria::Opcional },
            avisos: aviso.into_iter().chain([Aviso::new("spicetify_se_abre")]).collect(),
            ..base()
        })
    }
}

/// GitHub deja 60 consultas por hora. Si no contesta, vale su última respuesta buena de menos de un día.
pub fn con_copia(copia: &std::path::Path, r: Result<Vec<u8>, Aviso>) -> Result<Vec<u8>, Aviso> {
    con_copia_si(copia, r, |d| interpretar(d).is_some())
}

/// Lo mismo para cualquier respuesta: solo se guarda la que `vale`.
pub fn con_copia_si(copia: &std::path::Path, r: Result<Vec<u8>, Aviso>, vale: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, Aviso> {
    const VALE: Duration = Duration::from_secs(24 * 3600);
    match r {
        Ok(d) => {
            if vale(&d) {
                let _ = std::fs::write(copia, &d);
            }
            Ok(d)
        }
        Err(a) if a.codigo == "cancelado" => Err(a),
        Err(a) => match std::fs::metadata(copia).and_then(|m| m.modified()) {
            Ok(t) if t.elapsed().is_ok_and(|e| e < VALE) => std::fs::read(copia).map_err(|_| a),
            _ => Err(a),
        },
    }
}

fn base() -> Candidato {
    Candidato {
        id: PROGRAMA.into(),
        nombre: "Spicetify".into(),
        fabricante: Some("Spicetify".into()),
        clave_instalado: Some(CLAVE.into()),
        codigos: vec![],
        familias: vec![],
        version_instalada: None,
        version_disponible: None,
        ofrecida: false,
        decide_el_proveedor: false,
        tipo: Tipo::Programa,
        categoria: Categoria::Recomendada,
        salto_de_rama: false,
        accion: Accion::Actualizar,
        ancla: None,
        avisos: vec![],
        detalle: Detalle {
            metodo: Some(ID.into()),
            compatible: Some(true),
            requiere_admin: Some(false),
            requiere_cerrar: Some(true),
            ..Default::default()
        },
    }
}

fn programa(u: &Publicada, instalada: Option<String>, orden: Comparacion) -> Candidato {
    let mut c = base();
    c.version_instalada = instalada;
    c.version_disponible = Some(u.version.clone());
    c.ofrecida = matches!(orden, Comparacion::HayNueva | Comparacion::SaltoDeRama);
    (c.detalle.fecha, c.detalle.tamano, c.detalle.novedades_url) = (u.fecha, u.tamano, u.enlace.clone());
    if u.hash.is_none() {
        // Sin hash publicado no se puede comprobar la descarga.
        c.accion = Accion::Ninguna;
        c.avisos.push(Aviso::new("spicetify_sin_hash"));
    }
    c
}

pub fn interpretar(json: &[u8]) -> Option<Publicada> {
    let j: serde_json::Value = serde_json::from_slice(json).ok()?;
    if j["draft"] != false || j["prerelease"] != false {
        return None;
    }
    let version = j["tag_name"].as_str()?.strip_prefix('v').filter(|v| version_valida(v))?.to_string();
    let paquete = paquete(&version);
    let archivo = j["assets"].as_array()?.iter().find(|a| a["name"] == paquete.as_str());
    let hash = archivo
        .and_then(|a| a["digest"].as_str()?.strip_prefix("sha256:"))
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_lowercase);
    Some(Publicada {
        fecha: j["published_at"].as_str().and_then(crate::util::unix_de_iso),
        enlace: j["html_url"].as_str().filter(|u| u.starts_with("https://github.com/spicetify/") && crate::abrir::enlace_valido(u)).map(String::from),
        tamano: archivo.and_then(|a| a["size"].as_u64()),
        hasta: j["body"].as_str().and_then(compatible_hasta),
        hash,
        version,
    })
}

pub fn paquete(version: &str) -> String {
    format!("spicetify-{version}-windows-x64.zip")
}

/// ``- Spotify for **Windows/Microsoft Store**: `1.2.14` -> `1.3.9` ``. Una sola línea así, o nada.
pub fn compatible_hasta(notas: &str) -> Option<String> {
    let mut lineas = notas.lines().map(str::trim).filter(|l| l.contains("Spotify for") && l.contains("Windows"));
    let l = lineas.next().filter(|_| lineas.next().is_none())?;
    let p: Vec<&str> = l.split('`').collect();
    let [_, desde, flecha, hasta, resto] = p[..] else { return None };
    (version_valida(desde) && version_valida(hasta) && flecha.trim() == "->" && resto.trim().is_empty() && cabe(desde, hasta)).then(|| hasta.to_string())
}
