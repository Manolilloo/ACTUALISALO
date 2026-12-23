//! Apps que gestionan ratones, teclados o placas. Aquí no se consulta nada en internet: se dice qué
//! hay que mirar en la propia app, y se corrige lo que otra fuente ofrece pero no puede hacer bien.

use super::*;
use crate::identidad::{mismo_fabricante, normalizar};

pub const ID: &str = "fabricantes";

pub struct Fabricantes;

impl Proveedor for Fabricantes {
    fn ficha(&self) -> Ficha {
        Ficha {
            id: ID,
            nombre: "Apps de fabricantes",
            detecta: false,
            descarga: false,
            instala: false,
            elige_canal: false,
            abre_app: None,
            requiere_admin_para_buscar: false,
            limite: Duration::from_secs(5),
        }
    }

    fn le_corresponde(&self, i: &Instalado) -> bool {
        es_synapse(i)
    }

    fn consultar(&self, inventario: &[Instalado], _: &Cancelacion) -> Result<Respuesta, Fallo> {
        let candidatos: Vec<_> = inventario.iter().filter(|i| es_synapse(i)).map(synapse).collect();
        if candidatos.is_empty() {
            return Err(Fallo::NoAplica);
        }
        Ok(Respuesta { candidatos, ..Default::default() })
    }
}

/// «Razer Synapse», con o sin número detrás.
fn es_synapse(i: &Instalado) -> bool {
    let nombre = normalizar(&i.nombre);
    i.origen == Origen::Registro
        && i.oculto.is_none()
        && (nombre == "razer synapse" || nombre.strip_prefix("razer synapse ").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())))
        && mismo_fabricante(&i.fabricante, &Some("Razer Inc.".into()))
}

/// El catálogo de WinGet lleva la versión del instalador, no la de Synapse, y Razer no publica otra.
/// Sin versión disponible, la fila sale como dudosa.
fn synapse(i: &Instalado) -> Candidato {
    Candidato {
        id: "razer-synapse".into(),
        nombre: i.nombre.clone(),
        fabricante: i.fabricante.clone(),
        clave_instalado: Some(i.clave.clone()),
        codigos: vec![],
        familias: vec![],
        version_instalada: i.version.clone(),
        version_disponible: None,
        ofrecida: true,
        decide_el_proveedor: false,
        tipo: Tipo::Programa,
        categoria: Categoria::Manual,
        salto_de_rama: false,
        accion: Accion::AbrirApp(Destino::RazerSynapse),
        ancla: None,
        avisos: vec![Aviso::new("fabricante_firmware")],
        detalle: Detalle { metodo: Some("app_del_fabricante".into()), ..Default::default() },
    }
}

/// Qué hacer con lo que WinGet ofrece de estas apps.
fn segun_winget(id: &str) -> Option<(Option<Destino>, &'static str)> {
    let id = id.to_lowercase();
    match id.as_str() {
        // La última con instalador corriente.
        "corsair.icue.4" => Some((None, "fabricante_firmware")),
        // Su ficha lleva `UpgradeBehavior: deny`: WinGet se niega a actualizarlo.
        _ if id.starts_with("corsair.icue.") => Some((Some(Destino::Icue), "fabricante_se_actualiza_sola")),
        // Su ficha avisa de que la detecta por otro componente, el SDK.
        "msi.msicenter" => Some((Some(Destino::MsiCenter), "fabricante_se_actualiza_sola")),
        "logitech.ghub" => Some((None, "fabricante_corta")),
        _ => None,
    }
}

/// Corrige las filas de las demás fuentes.
pub fn corregir(filas: &mut Vec<Fila>) {
    let propias: Vec<_> = filas.iter().filter(|f| f.proveedor == ID).map(|f| f.clave_instalado.clone()).collect();
    filas.retain(|f| f.proveedor == ID || !propias.contains(&f.clave_instalado));
    for f in filas.iter_mut().filter(|f| f.proveedor == "winget") {
        let Some((destino, aviso)) = f.id.strip_prefix("winget:").and_then(segun_winget) else { continue };
        if let Some(d) = destino {
            (f.accion, f.marcable) = (Accion::AbrirApp(d), false);
        }
        f.avisos.push(Aviso::new(aviso));
    }
}
