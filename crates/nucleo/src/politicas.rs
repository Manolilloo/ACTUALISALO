//! Qué se marca por defecto y qué ha decidido el usuario: excluir, posponer, fijar y canal.

use crate::modelo::*;
use crate::version::dentro_de;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Politica {
    pub excluida: bool,
    pub pospuesta_hasta: Option<i64>,
    /// Versión o rama que no se debe abandonar: `8.0`, `1.2.3`.
    pub fijada: Option<String>,
    pub acepta_beta: bool,
}

impl Politica {
    pub fn vacia(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TipoNvidia {
    #[default]
    GameReady,
    Studio,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Ajustes {
    pub nvidia: TipoNvidia,
    /// Días que se deja reposar lo no urgente. 0 = desactivado.
    pub espera_dias: u32,
    /// Carpeta donde el usuario guarda sus programas portables. Vacía: no se miran.
    pub portables: String,
    /// Programas que el usuario ha unido a mano con un paquete de WinGet.
    pub enlaces: Vec<Enlace>,
    /// Cómo se ve y se comporta la ventana. No cambia qué se busca ni qué se instala.
    pub ventana: Preferencias,
}

/// Gustos de la ventana. Todo a 0 o `false` es lo de siempre: así un archivo viejo se lee igual.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Preferencias {
    /// 0 el de Windows, 1 claro, 2 oscuro.
    pub tema: u8,
    /// 0 uva, 1 mar, 2 chicle, 3 bosque.
    pub acento: u8,
    pub sin_salo: bool,
    pub compacta: bool,
    /// 0 como Windows, 1 siempre, 2 mínimas.
    pub animaciones: u8,
    pub fondo_liso: bool,
    pub sin_iconos: bool,
    /// 0 si el resultado es viejo, 1 siempre, 2 nunca.
    pub buscar_al_abrir: u8,
    /// ACTUALISALO no se actualiza sola.
    pub sin_actualizarse: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Enlace {
    /// Clave del programa en el inventario.
    pub clave: String,
    pub nombre: String,
    /// Identificador del paquete en WinGet. Vacío si va por GitHub.
    pub winget: String,
    /// Proyecto de GitHub, «autor/proyecto». Solo avisa.
    #[serde(default)]
    pub github: String,
}

impl Enlace {
    pub fn fuente(&self) -> String {
        if self.github.is_empty() { self.winget.clone() } else { format!("github.com/{}", self.github) }
    }
}

pub type Politicas = BTreeMap<String, Politica>;

/// Reparte otra vez las filas según las políticas y calcula qué sale marcado. Se puede repetir sin
/// buscar de nuevo cuando el usuario cambia algo.
pub fn aplicar(r: &mut Resultado, politicas: &Politicas, ajustes: &Ajustes, ahora: i64) {
    let mut todas = std::mem::take(&mut r.filas);
    let (motor, usuario): (Vec<_>, Vec<_>) = std::mem::take(&mut r.apartadas).into_iter().partition(|f| f.apartada_por_motor);
    r.apartadas = motor;
    todas.extend(usuario);
    let sin_politica = Politica::default();
    for mut f in todas {
        let p = politicas.get(&f.id).unwrap_or(&sin_politica);
        f.marcada = false;
        f.apartada_por_usuario = apartar(&f, p, ahora);
        match f.apartada_por_usuario {
            Some(_) => r.apartadas.push(f),
            None => {
                f.avisos.retain(|a| a.codigo != "en_espera" && a.codigo != "en_espera_sin_fecha");
                let espera = en_espera(&f, ajustes, ahora);
                f.marcada = espera.is_none() && segura(&f);
                f.avisos.extend(espera);
                r.filas.push(f);
            }
        }
    }
    r.filas.sort_by(|a, b| {
        let orden = |f: &Fila| (f.estado as u8, f.categoria);
        orden(a).cmp(&orden(b)).then_with(|| a.nombre.to_lowercase().cmp(&b.nombre.to_lowercase()))
    });
}

/// Motivo para quitarla de la lista. Lo dudoso también se puede excluir o posponer.
fn apartar(f: &Fila, p: &Politica, ahora: i64) -> Option<Aviso> {
    if p.excluida {
        return Some(Aviso::new("excluida"));
    }
    if let Some(hasta) = p.pospuesta_hasta.filter(|h| *h > ahora) {
        return Some(Aviso::con("pospuesta", crate::util::fecha(hasta)));
    }
    if let Some(v) = &p.fijada {
        if !f.disponible.as_deref().is_some_and(|d| dentro_de(d, v)) {
            return Some(Aviso::con("fijada", v.clone()));
        }
    }
    (f.categoria == Categoria::Beta && !p.acepta_beta).then(|| Aviso::new("beta_no_elegida"))
}

/// Solo lo estable, de la misma rama, bien identificado, de fuente oficial y de riesgo bajo.
fn segura(f: &Fila) -> bool {
    f.marcable
        && f.estado == Estado::Actualizacion
        && f.riesgo == Riesgo::Bajo
        && f.confianza > Confianza::SoloNombre
        && !matches!(f.tipo, Tipo::Driver | Tipo::Firmware)
        && matches!(f.categoria, Categoria::SeguridadCritica | Categoria::Importante | Categoria::Recomendada)
        && f.ancla != Some(Ancla::Suave)
        && !f.avisos.iter().any(|a| NO_MARCAR.contains(&a.codigo.as_str()))
}

/// Avisos que impiden marcar por defecto.
const NO_MARCAR: [&str; 2] = ["pins_no_leidos", "windows_en_pausa"];

/// Las de seguridad ignoran la espera.
fn en_espera(f: &Fila, a: &Ajustes, ahora: i64) -> Option<Aviso> {
    if a.espera_dias == 0 || matches!(f.categoria, Categoria::SeguridadCritica | Categoria::Importante) {
        return None;
    }
    match f.detalle.fecha {
        None => Some(Aviso::new("en_espera_sin_fecha")),
        Some(fecha) => {
            let hasta = fecha + i64::from(a.espera_dias) * 86_400;
            (hasta > ahora).then(|| Aviso::con("en_espera", crate::util::fecha(hasta)))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seleccion {
    Todo,
    Nada,
    Recomendadas,
    Categoria(Categoria),
}

/// Marca de golpe. «Todo» deja fuera firmware, saltos de rama y dudosos.
pub fn seleccionar(filas: &mut [Fila], s: Seleccion) {
    for f in filas {
        let posible = f.marcable && f.estado == Estado::Actualizacion;
        match s {
            Seleccion::Todo => f.marcada = posible,
            Seleccion::Nada => f.marcada = false,
            Seleccion::Recomendadas => f.marcada = segura(f) && !f.avisos.iter().any(|a| a.codigo.starts_with("en_espera")),
            Seleccion::Categoria(c) => f.marcada |= posible && f.categoria == c,
        }
    }
}
