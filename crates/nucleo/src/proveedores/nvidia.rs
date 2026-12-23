//! NVIDIA: solo consulta. El servicio no está documentado, así que cualquier cosa rara es «no comprobado».
//! Se envía el modelo (como número de producto), el sistema y el tipo de driver. Nada más.

use super::*;
use crate::inventario::drivers::PANTALLA;
use crate::politicas::TipoNvidia;
use crate::red;
use crate::version::{comparar, leer, Comparacion, Lectura};

const WINDOWS_11: u32 = 135;
const MODELOS: (&str, &str) = ("www.nvidia.com", "/Download/API/lookupValueSearch.aspx?TypeID=3");
const SERVICIO: &str = "gfwsl.geforce.com";

pub struct Nvidia {
    pub preferencia: TipoNvidia,
}

#[derive(Debug, PartialEq)]
pub struct Publicada {
    pub version: String,
    pub fecha: Option<i64>,
    pub tamano: Option<u64>,
    pub enlace: Option<String>,
}

/// Función que hace la petición: servidor y ruta. Las pruebas ponen la suya.
pub type Pedir<'a> = &'a dyn Fn(&str, &str) -> Result<Vec<u8>, Aviso>;

impl Proveedor for Nvidia {
    fn ficha(&self) -> Ficha {
        Ficha {
            id: "nvidia",
            nombre: "NVIDIA",
            detecta: true,
            descarga: false,
            instala: false,
            elige_canal: true,
            abre_app: Some(Destino::NvidiaApp),
            requiere_admin_para_buscar: false,
            limite: Duration::from_secs(30),
        }
    }

    fn le_corresponde(&self, i: &Instalado) -> bool {
        es_grafica(i) || es_driver_en_registro(i)
    }

    fn consultar(&self, inventario: &[Instalado], cancelar: &Cancelacion) -> Result<Respuesta, Fallo> {
        self.consultar_con(inventario, cancelar, &|servidor, ruta| red::pedir(servidor, 443, ruta))
    }

    fn variante(&self) -> &'static str {
        match self.preferencia {
            TipoNvidia::GameReady => "game-ready",
            TipoNvidia::Studio => "studio",
        }
    }
}

fn es_grafica(i: &Instalado) -> bool {
    i.origen == Origen::Driver && i.clave.contains(PANTALLA) && i.familia.as_deref().is_some_and(|f| f.contains("ven_10de"))
}

/// La entrada «NVIDIA Controlador de gráficos» del registro describe el mismo driver.
fn es_driver_en_registro(i: &Instalado) -> bool {
    i.codigo.as_deref().is_some_and(|c| c.ends_with("_display.driver") && c.starts_with("{b2fe1952-"))
}

impl Nvidia {
    pub fn consultar_con(&self, inventario: &[Instalado], cancelar: &Cancelacion, pedir: Pedir) -> Result<Respuesta, Fallo> {
        let grafica = inventario.iter().find(|i| es_grafica(i)).ok_or(Fallo::NoAplica)?;
        let instalada = grafica.version.as_deref().and_then(version_nvidia).ok_or_else(|| Aviso::new("nvidia_version_local"))?;

        let xml = pedir(MODELOS.0, MODELOS.1)?;
        let productos = buscar_modelo(&String::from_utf8_lossy(&xml), &grafica.nombre);
        // Algunos modelos existen en sobremesa y portátil con el mismo nombre: solo vale si coinciden.
        let mut publicada: Option<Publicada> = None;
        for p in productos {
            if cancelar.cancelado() {
                return Err(Aviso::new("cancelado").into());
            }
            let nueva = interpretar(&pedir(SERVICIO, &self.ruta(p))?).ok_or_else(|| Aviso::new("nvidia_no_reconocida"))?;
            if publicada.as_ref().is_some_and(|a| a.version != nueva.version) {
                return Err(Aviso::new("nvidia_ambigua").into());
            }
            publicada = Some(nueva);
        }
        let nueva = publicada.ok_or_else(|| Aviso::con("nvidia_modelo", grafica.nombre.clone()))?;
        let (Lectura::Exacta(a), Lectura::Exacta(b)) = (leer(&instalada), leer(&nueva.version)) else {
            return Err(Aviso::new("nvidia_no_reconocida").into());
        };
        let nombre = if self.preferencia == TipoNvidia::Studio { "nvidia.studio" } else { "nvidia.game_ready" };
        Ok(Respuesta {
            comprobados: inventario.iter().filter(|i| self.le_corresponde(i)).map(|i| i.clave.clone()).collect(),
            candidatos: vec![Candidato {
                id: "driver-grafico".into(),
                nombre: crate::textos::con(nombre, &[&grafica.nombre]),
                fabricante: Some("NVIDIA".into()),
                clave_instalado: Some(grafica.clave.clone()),
                codigos: vec![],
                familias: vec![],
                version_instalada: Some(instalada),
                version_disponible: Some(nueva.version),
                ofrecida: comparar(&a, &b, "") == Comparacion::HayNueva,
                decide_el_proveedor: true,
                tipo: Tipo::Driver,
                categoria: Categoria::Recomendada,
                salto_de_rama: false,
                accion: Accion::AbrirApp(Destino::NvidiaApp),
                ancla: None,
                avisos: vec![],
                detalle: Detalle {
                    fecha: nueva.fecha,
                    tamano: nueva.tamano,
                    novedades_url: nueva.enlace,
                    metodo: Some("nvidia_app".into()),
                    compatible: Some(true),
                    requiere_admin: Some(true),
                    ..Default::default()
                },
            }],
            ..Default::default()
        })
    }

    pub fn ruta(&self, producto: u32) -> String {
        let studio = u8::from(self.preferencia == TipoNvidia::Studio);
        format!(
            "/services_toolkit/services/com/nvidia/services/AjaxDriverService.php?func=DriverManualLookup\
             &pfid={producto}&osID={WINDOWS_11}&languageCode=1033&dch=1&upCRD={studio}&sort1=0&numberOfResults=5"
        )
    }
}

/// `32.0.16.2147` → `621.47`: cuentan las cinco últimas cifras.
pub fn version_nvidia(windows: &str) -> Option<String> {
    let p: Vec<u32> = windows.split('.').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let [_, _, c, d] = p[..] else { return None };
    let n = (c % 10) * 10_000 + d;
    (d < 10_000 && n >= 10_000).then(|| format!("{}.{:02}", n / 100, n % 100))
}

/// Números de producto cuyo nombre coincide exactamente con la gráfica.
pub fn buscar_modelo(xml: &str, grafica: &str) -> Vec<u32> {
    fn limpio(s: &str) -> String {
        let s = s.trim().to_lowercase();
        s.strip_prefix("nvidia ").unwrap_or(&s).to_string()
    }
    fn dentro<'a>(t: &'a str, etiqueta: &str) -> Option<&'a str> {
        let (_, t) = t.split_once(&format!("<{etiqueta}>"))?;
        Some(t.split_once(&format!("</{etiqueta}>"))?.0)
    }
    let buscado = limpio(grafica);
    let mut v: Vec<u32> = xml
        .split("<LookupValue ")
        .filter(|t| dentro(t, "Name").is_some_and(|n| limpio(n) == buscado))
        .filter_map(|t| dentro(t, "Value")?.trim().parse().ok())
        .collect();
    v.sort();
    v.dedup();
    v.truncate(3);
    v
}

pub fn interpretar(json: &[u8]) -> Option<Publicada> {
    let j: serde_json::Value = serde_json::from_slice(json).ok()?;
    // Pese a su nombre, «Success» es el número de resultados.
    if j["Success"].as_str()?.parse::<u32>().ok()? == 0 {
        return None;
    }
    // La primera que no sea beta; vienen de más nueva a más antigua.
    let d = j["IDS"].as_array()?.iter().map(|x| &x["downloadInfo"]).find(|d| d["IsBeta"] == "0")?;
    let version = d["Version"].as_str()?.to_string();
    let cifras = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    if !version.split_once('.').is_some_and(|(a, b)| cifras(a, 3) && cifras(b, 2)) {
        return None;
    }
    Some(Publicada {
        version,
        fecha: d["ReleaseDateTime"].as_str().and_then(leer_fecha),
        tamano: d["DownloadURLFileSize"].as_str().and_then(leer_tamano),
        enlace: d["DetailsURL"].as_str().filter(|u| u.starts_with("https://www.nvidia.com/") && crate::abrir::enlace_valido(u)).map(String::from),
    })
}

/// `Tue Dec 01, 2026`
fn leer_fecha(s: &str) -> Option<i64> {
    const MESES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let p: Vec<&str> = s.split([' ', ',']).filter(|x| !x.is_empty()).collect();
    let [_, mes, dia, anio] = p[..] else { return None };
    let mes = MESES.iter().position(|m| *m == mes)? as u16 + 1;
    crate::util::unix_de(anio.parse().ok()?, mes, dia.parse().ok()?)
}

/// `1.04 GB`
fn leer_tamano(s: &str) -> Option<u64> {
    let (n, u) = s.trim().split_once(' ')?;
    let factor = match u {
        "KB" => 1u64 << 10,
        "MB" => 1 << 20,
        "GB" => 1 << 30,
        _ => return None,
    };
    n.parse::<f64>().ok().filter(|n| (0.0..1e4).contains(n)).map(|n| (n * factor as f64) as u64)
}
