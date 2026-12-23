//! Convierte lo marcado en órdenes, ya ordenadas. No ejecuta nada.

use super::Orden;
use crate::modelo::*;
use crate::spicetify::{ID, PRIMERO, PROGRAMA, REPARAR, SPOTIFY_WINGET};
use std::collections::HashMap;

/// El propio instalador de WinGet: actualizarlo corta la conexión con él, así que va detrás de lo demás.
const APP_INSTALLER: &str = "Microsoft.AppInstaller";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub ordenes: Vec<Orden>,
    /// Lo pedido que no se va a hacer, con su motivo.
    pub rechazadas: Vec<(String, Aviso)>,
}

/// `confirmados`: saltos de rama y dudosas que el usuario ha aceptado uno a uno.
pub fn planificar(filas: &[Fila], inventario: &[Instalado], elegidas: &[String], confirmados: &[String]) -> Plan {
    let mut plan = Plan::default();
    let mut veces: HashMap<&str, usize> = HashMap::new();
    filas.iter().for_each(|f| *veces.entry(&f.id).or_default() += 1);
    let mut vistas = std::collections::HashSet::new();
    for id in elegidas {
        if !vistas.insert(id) {
            continue;
        }
        let r = match filas.iter().find(|f| f.id == *id) {
            None => Err(Aviso::new("ya_no_esta")),
            // La fuente no permite decir cuál de las dos instalaciones se quiere.
            Some(_) if veces[id.as_str()] > 1 => Err(Aviso::new("instalacion_ambigua")),
            Some(f) => revisar(f, confirmados).map(|_| orden(f, inventario)),
        };
        match r {
            Ok(o) => plan.ordenes.push(o),
            Err(a) => plan.rechazadas.push((id.clone(), a)),
        }
    }
    plan.rechazadas.extend(quitar_sueltas(&mut plan.ordenes));
    // Estable: dentro de cada fase se respeta el orden de la lista.
    plan.ordenes.sort_by_key(fase);
    plan
}

/// Quita lo que depende de algo que no se va a hacer.
pub fn quitar_sueltas(ordenes: &mut Vec<Orden>) -> Vec<(String, Aviso)> {
    let mut quitadas = vec![];
    loop {
        let suelta = |o: &Orden| o.depende_de.iter().any(|d| !ordenes.iter().any(|x| x.id == *d));
        let Some(n) = ordenes.iter().position(suelta) else { return quitadas };
        quitadas.push((ordenes.remove(n).id, Aviso::new("spicetify_falta")));
    }
}

/// Si van los dos, Spicetify primero, también con un Spotify que aún no admite: es la versión nueva la que
/// tiene que volver a personalizarlo. Sin esto iría antes el que se descargara antes.
pub fn spicetify_antes(ordenes: &mut [Orden]) {
    let Some(id) = ordenes.iter().find(|o| o.proveedor == ID && o.paquete == PROGRAMA).map(|o| o.id.clone()) else { return };
    for o in ordenes.iter_mut().filter(|o| o.paquete == SPOTIFY_WINGET || o.proveedor == ID && o.paquete == REPARAR) {
        if !o.depende_de.contains(&id) {
            o.depende_de.push(id.clone());
        }
    }
}

/// Última barrera antes de instalar: no se fía de lo que haya marcado la interfaz.
fn revisar(f: &Fila, confirmados: &[String]) -> Result<(), Aviso> {
    if f.tipo == Tipo::Firmware {
        return Err(Aviso::new("firmware_no"));
    }
    if f.apartada_por_motor || f.apartada_por_usuario.is_some() || !f.marcable || f.accion != Accion::Actualizar || f.confianza == Confianza::SoloNombre {
        return Err(Aviso::new("no_instalable"));
    }
    if f.estado == Estado::SaltoDeRama && !confirmados.contains(&f.id) {
        return Err(Aviso::new("salto_sin_confirmar"));
    }
    if f.estado == Estado::Dudoso && !confirmados.contains(&f.id) {
        return Err(Aviso::new("dudosa_sin_confirmar"));
    }
    Ok(())
}

fn orden(f: &Fila, inventario: &[Instalado]) -> Orden {
    let instalado = f.clave_instalado.as_ref().and_then(|c| inventario.iter().find(|i| i.clave == *c));
    Orden {
        id: f.id.clone(),
        proveedor: f.proveedor.clone(),
        paquete: f.id.strip_prefix(&format!("{}:", f.proveedor)).unwrap_or(&f.id).into(),
        nombre: f.nombre.clone(),
        desde: f.instalada.clone(),
        hasta: f.disponible.clone(),
        clave_instalado: f.clave_instalado.clone(),
        tipo: f.tipo,
        ambito: instalado.map_or(Ambito::Equipo, |i| i.ambito),
        instalador: f.detalle.metodo.clone(),
        depende_de: f.avisos.iter().filter(|a| a.codigo == PRIMERO).flat_map(|a| a.datos.clone()).collect(),
    }
}

/// Primero lo que no necesita permisos; al final lo que suele pedir reinicio.
pub fn fase(o: &Orden) -> u8 {
    match o.tipo {
        Tipo::Driver => 4,
        Tipo::Sistema => 5,
        _ if o.paquete.eq_ignore_ascii_case(APP_INSTALLER) => 3,
        _ if o.proveedor == "store" => 1,
        // Detrás de Spotify: al actualizarlo ya se vuelve a personalizar.
        _ if o.proveedor == ID && o.paquete == REPARAR => 1,
        _ if o.ambito == Ambito::Usuario => 0,
        _ => 2,
    }
}
