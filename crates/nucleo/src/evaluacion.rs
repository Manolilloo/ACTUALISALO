//! Convierte inventario + respuestas en filas, apartadas y cobertura. Función pura: es lo que se prueba.

use crate::identidad;
use crate::modelo::*;
use crate::version::{comparar, dentro_de, leer, Comparacion, Lectura};
use std::collections::{BTreeMap, HashSet};

/// Lo que se sabe de un proveedor en un momento dado.
pub struct Parcial {
    pub informe: InformeProveedor,
    pub respuesta: Option<Respuesta>,
    /// Claves del inventario que este proveedor debería poder comprobar.
    pub le_corresponden: HashSet<String>,
}

/// Proveedor que manda sobre lo instalado por un gestor.
fn proveedor_que_manda(g: Gestor) -> Option<&'static str> {
    match g {
        Gestor::Store => Some("store"),
        Gestor::Instalador | Gestor::Steam => None,
    }
}

enum Veredicto {
    AlDia,
    Mostrar(Estado, Option<Aviso>),
    Apartar(Aviso),
}

pub fn evaluar(inventario: &[Instalado], parciales: &[Parcial]) -> (Vec<Fila>, Vec<Fila>, Cobertura) {
    let (mut filas, mut apartadas) = (vec![], vec![]);
    let mut comprobados: HashSet<&str> = HashSet::new();
    let mut dudosos: HashSet<&str> = HashSet::new();
    let mut vistos: HashSet<String> = HashSet::new();

    for p in parciales {
        let Some(r) = &p.respuesta else { continue };
        for clave in &r.comprobados {
            if let Some(i) = inventario.iter().find(|i| i.clave == *clave || i.duplicados.contains(clave)) {
                comprobados.insert(&i.clave);
            }
        }
        for c in &r.candidatos {
            let union = identidad::buscar(c, inventario);
            let (veredicto, instalada) = juzgar(c, union, &p.informe.id, parciales);
            if let Some((i, _)) = union {
                match &veredicto {
                    Veredicto::Mostrar(Estado::Dudoso, _) => dudosos.insert(&i.clave),
                    // Si manda otro proveedor, es él quien tiene que darlo por comprobado.
                    Veredicto::Apartar(_) if proveedor_que_manda(i.gestor).is_some_and(|m| m != p.informe.id) => false,
                    _ => comprobados.insert(&i.clave),
                };
            }
            let (estado, motivo, apartada) = match veredicto {
                Veredicto::AlDia => continue,
                Veredicto::Mostrar(e, m) => (e, m, false),
                Veredicto::Apartar(m) => (Estado::Actualizacion, Some(m), true),
            };
            let fila = montar_fila(c, &p.informe.id, union, estado, motivo, apartada, instalada);
            // El mismo paquete puede describir dos instalaciones; una misma no se repite.
            if !vistos.insert(format!("{}|{}", fila.id, fila.clave_instalado.as_deref().unwrap_or(""))) {
                continue;
            }
            if apartada { &mut apartadas } else { &mut filas }.push(fila);
        }
    }
    cuidar_spotify(&mut filas, inventario, parciales);
    crate::proveedores::fabricantes::corregir(&mut filas);
    filas.sort_by(|a, b| {
        let orden = |f: &Fila| (f.estado as u8, f.categoria);
        orden(a).cmp(&orden(b)).then_with(|| a.nombre.to_lowercase().cmp(&b.nombre.to_lowercase()))
    });
    let cobertura = cubrir(inventario, parciales, &comprobados, &dudosos);
    (filas, apartadas, cobertura)
}

/// Actualizar Spotify quita la personalización de Spicetify, y puede que aún no haya una compatible.
/// Mientras no conste que la hay, no se marca.
fn cuidar_spotify(filas: &mut [Fila], inventario: &[Instalado], parciales: &[Parcial]) {
    use crate::spicetify::*;
    if !inventario.iter().any(|i| i.clave == CLAVE) {
        return;
    }
    let respuesta = parciales.iter().find(|p| p.informe.id == ID).and_then(|p| p.respuesta.as_ref());
    let personalizacion = respuesta.and_then(|r| r.personalizacion.as_ref());
    if personalizacion == Some(&Personalizacion::SinUsar) {
        return;
    }
    let listas: Vec<String> = filas.iter().filter(|f| f.marcable && f.estado == Estado::Actualizacion).map(|f| f.id.clone()).collect();
    for f in filas.iter_mut().filter(|f| f.proveedor != ID) {
        let Some(i) = f.clave_instalado.as_ref().and_then(|c| inventario.iter().find(|i| i.clave == *c)) else { continue };
        if !es_spotify_de_escritorio(i) && !es_spotify_de_la_store(i) {
            continue;
        }
        let (aviso, segura) = match personalizacion {
            _ if es_spotify_de_la_store(i) => (Aviso::new("spicetify_store"), false),
            Some(Personalizacion::Hasta { version, antes }) => match antes {
                _ if !f.disponible.as_deref().is_some_and(|d| cabe(d, version)) => (Aviso::con("spicetify_incompatible", version.clone()), false),
                None => (Aviso::new("spicetify_se_aplica"), true),
                Some(id) if listas.contains(id) => (Aviso::con(PRIMERO, id.clone()), true),
                Some(_) => (Aviso::new("spicetify_sin_confirmar"), false),
            },
            Some(Personalizacion::SinConfirmar(a)) => (a.clone(), false),
            _ => (Aviso::new("spicetify_sin_comprobar"), false),
        };
        f.avisos.push(aviso);
        if !segura && f.riesgo == Riesgo::Bajo {
            f.riesgo = Riesgo::Medio;
        }
    }
}

/// Decide qué hacer con un candidato y qué versión instalada enseñar.
fn juzgar(c: &Candidato, union: Option<(&Instalado, Confianza)>, proveedor: &str, parciales: &[Parcial]) -> (Veredicto, Option<String>) {
    use Veredicto::*;
    let local = union.and_then(|(i, _)| i.version.clone());
    let leida = c.version_instalada.as_deref().map(leer).unwrap_or(Lectura::Desconocida);
    // La versión del proveedor ya está en la numeración de su catálogo; si no la sabe, la local.
    let instalada = match leida {
        Lectura::Exacta(_) | Lectura::Ilegible => c.version_instalada.clone(),
        _ => local.clone(),
    };
    let dudoso = |codigo: &str| Mostrar(Estado::Dudoso, Some(Aviso::new(codigo)));

    let veredicto = if c.decide_el_proveedor {
        match c.ofrecida {
            false => AlDia,
            true if c.salto_de_rama => Mostrar(Estado::SaltoDeRama, Some(Aviso::new("salto_de_rama"))),
            true => Mostrar(Estado::Actualizacion, None),
        }
    } else {
        comparar_con_catalogo(c, &leida, &instalada, union)
    };
    if matches!(veredicto, AlDia) {
        return (AlDia, instalada);
    }
    let Some((i, confianza)) = union else { return (veredicto, instalada) };

    if let Some(motivo) = i.oculto.filter(|m| *m != MotivoOculto::JuegoDeLauncher) {
        return (Apartar(Aviso::con("componente_oculto", crate::textos::de_codigo("oculto", &motivo))), instalada);
    }
    if i.gestor == Gestor::Steam {
        return (dudoso("lo_gestiona_steam"), instalada);
    }
    if let Some(manda) = proveedor_que_manda(i.gestor).filter(|m| *m != proveedor) {
        // Dos fuentes se contradicen: decide la que gestiona la instalación.
        let estado = parciales.iter().find(|p| p.informe.id == manda);
        let la_ofrece = |r: &Respuesta| r.candidatos.iter().any(|x| i.familia.as_ref().is_some_and(|f| x.familias.contains(f)));
        if estado.and_then(|p| p.respuesta.as_ref()).is_some_and(la_ofrece) {
            // Ya sale por su gestor: una sola fila.
            return (AlDia, instalada);
        }
        let motivo = match estado.map(|p| &p.informe.estado) {
            Some(EstadoProveedor::Correcto { .. }) => return (Apartar(Aviso::new("lo_gestiona_store")), instalada),
            Some(EstadoProveedor::Pendiente) => "espera_a_store",
            _ => "store_sin_comprobar",
        };
        return (dudoso(motivo), instalada);
    }
    if confianza == Confianza::SoloNombre && matches!(veredicto, Mostrar(Estado::Actualizacion, _)) {
        return (dudoso("solo_nombre"), instalada);
    }
    if let Some(Ancla::Bloqueada) = c.ancla {
        return (Apartar(Aviso::new("pin_bloqueada")), instalada);
    }
    if let (Some(Ancla::Rango(patron)), Some(v)) = (&c.ancla, &c.version_disponible) {
        if !dentro_de(v, patron) {
            return (Apartar(Aviso::con("pin_rango", patron.clone())), instalada);
        }
    }
    (veredicto, instalada)
}

fn comparar_con_catalogo(c: &Candidato, leida: &Lectura, instalada: &Option<String>, union: Option<(&Instalado, Confianza)>) -> Veredicto {
    use Veredicto::*;
    let dudoso = |codigo: &str| Mostrar(Estado::Dudoso, Some(Aviso::new(codigo)));
    let disponible = match c.version_disponible.as_deref().map(leer) {
        Some(Lectura::Exacta(v)) => v,
        None | Some(Lectura::Desconocida) => return if c.ofrecida { dudoso("disponible_desconocida") } else { AlDia },
        // Si el propio texto coincide no hace falta entenderlo.
        _ if c.version_disponible == c.version_instalada => return AlDia,
        _ => return dudoso("version_ilegible"),
    };
    match leida {
        Lectura::MayorQue(v) if comparar(&disponible, v, "") != Comparacion::HayNueva => return AlDia,
        _ => {}
    }
    let anterior_segura = matches!(leida, Lectura::MenorQue(v)
        if matches!(comparar(v, &disponible, ""), Comparacion::Igual | Comparacion::HayNueva | Comparacion::SaltoDeRama));
    let Some(Lectura::Exacta(actual)) = instalada.as_deref().map(leer) else {
        return dudoso(if instalada.is_some() { "version_ilegible" } else { "instalada_desconocida" });
    };
    let nombre = union.map(|(i, _)| i.nombre.as_str()).unwrap_or(&c.nombre);
    match comparar(&actual, &disponible, nombre) {
        Comparacion::Igual | Comparacion::InstaladaMasNueva if c.ofrecida => dudoso("fuente_contradictoria"),
        Comparacion::Igual | Comparacion::InstaladaMasNueva => AlDia,
        Comparacion::NoComparable if anterior_segura => dudoso("no_comparable_anterior"),
        Comparacion::NoComparable => dudoso("no_comparable"),
        // El catálogo tiene algo mayor, pero el proveedor no lo ofrece para esta instalación.
        _ if !c.ofrecida => dudoso("no_ofrecida"),
        Comparacion::SaltoDeRama => Mostrar(Estado::SaltoDeRama, Some(Aviso::new("salto_de_rama"))),
        // Android Studio se registra como «2026.2» aunque sea la 2026.2.3.6: puede estar al día.
        Comparacion::HayNueva if actual.es_resumen_de(&disponible) => dudoso("version_incompleta"),
        Comparacion::HayNueva => Mostrar(Estado::Actualizacion, None),
    }
}

/// Dudas sobre el número de versión, no sobre qué programa es. Si WinGet la ofrece para esa instalación, se
/// puede actualizar si el usuario la marca y la confirma. Nunca sale marcada.
const DUDAS_DE_VERSION: [&str; 3] = ["version_incompleta", "no_comparable_anterior", "version_ilegible"];

fn montar_fila(c: &Candidato, proveedor: &str, union: Option<(&Instalado, Confianza)>, estado: Estado, motivo: Option<Aviso>, apartada: bool, instalada: Option<String>) -> Fila {
    let instalado = union.map(|(i, _)| i);
    let previa = matches!(c.version_disponible.as_deref().map(leer), Some(Lectura::Exacta(v)) if v.previa)
        && !matches!(instalada.as_deref().map(leer), Some(Lectura::Exacta(v)) if v.previa);
    let categoria = match (c.tipo, estado) {
        (Tipo::Firmware, _) => Categoria::Firmware,
        _ if c.detalle.compatible == Some(false) => Categoria::NoCompatible,
        _ if previa => Categoria::Beta,
        (_, Estado::Dudoso) => Categoria::Manual,
        (_, Estado::SaltoDeRama) if c.categoria == Categoria::Recomendada => Categoria::Opcional,
        _ => c.categoria,
    };
    let confianza = union.map(|(_, x)| x).unwrap_or(Confianza::Catalogo);
    let riesgo = match c.tipo {
        Tipo::Firmware => Riesgo::Alto,
        Tipo::Driver => Riesgo::Medio,
        _ if estado != Estado::Actualizacion || confianza == Confianza::SoloNombre => Riesgo::Medio,
        _ if matches!(categoria, Categoria::Beta | Categoria::NoCompatible) => Riesgo::Medio,
        Tipo::Sistema if categoria == Categoria::Opcional => Riesgo::Medio,
        _ => Riesgo::Bajo,
    };
    let se_puede = estado != Estado::Dudoso
        || proveedor == "winget" && c.ofrecida && confianza != Confianza::SoloNombre && motivo.as_ref().is_some_and(|m| DUDAS_DE_VERSION.contains(&m.codigo.as_str()));
    let mut avisos = c.avisos.clone();
    if instalado.is_some_and(|i| i.version_del_ejecutable && i.version == instalada) && instalada.is_some() {
        avisos.push(Aviso::new("version_del_ejecutable"));
    }
    if c.ancla == Some(Ancla::Suave) {
        avisos.push(Aviso::new("pin_suave"));
    }
    if c.detalle.requiere_reinicio == Some(true) {
        avisos.push(Aviso::new("reinicio"));
    }
    Fila {
        id: format!("{proveedor}:{}", c.id),
        proveedor: proveedor.into(),
        nombre: instalado.map(|i| i.nombre.clone()).filter(|_| c.tipo == Tipo::Programa && proveedor != crate::spicetify::ID).unwrap_or_else(|| c.nombre.clone()),
        instalada,
        disponible: c.version_disponible.clone(),
        tipo: c.tipo,
        estado,
        categoria,
        riesgo,
        confianza,
        fabricante: c.fabricante.clone().or_else(|| instalado.and_then(|i| i.fabricante.clone())),
        clave_instalado: instalado.map(|i| i.clave.clone()),
        accion: if !se_puede && c.accion == Accion::Actualizar { Accion::Ninguna } else { c.accion },
        marcable: !apartada && se_puede && c.accion == Accion::Actualizar && c.tipo != Tipo::Firmware && c.detalle.compatible != Some(false),
        marcada: false,
        motivo,
        apartada_por_usuario: None,
        apartada_por_motor: apartada,
        avisos,
        ancla: c.ancla.clone(),
        detalle: c.detalle.clone(),
    }
}

fn cubrir(inventario: &[Instalado], parciales: &[Parcial], comprobados: &HashSet<&str>, dudosos: &HashSet<&str>) -> Cobertura {
    let mut c = Cobertura {
        fallos: parciales.iter().filter(|p| p.informe.estado.es_fallo()).map(|p| p.informe.nombre.clone()).collect(),
        ..Default::default()
    };
    for i in inventario {
        let clave = i.clave.as_str();
        let (dudoso, comprobado) = (dudosos.contains(clave), comprobados.contains(clave));
        // Un juego o componente oculto solo cuenta si ha acabado en la lista.
        if i.oculto.is_some() && !dudoso {
            continue;
        }
        let falta = parciales.iter().any(|p| p.informe.estado.sin_respuesta() && p.le_corresponden.contains(clave));
        if i.origen == Origen::Driver {
            match comprobado {
                true => c.drivers_comprobados += 1,
                false => c.drivers_sin_comprobar += 1,
            }
        } else if dudoso {
            c.dudosos += 1;
        } else if comprobado {
            c.comprobados += 1;
        } else if falta {
            c.sin_comprobar += 1;
        } else {
            c.sin_fuente += 1;
            c.lista_sin_fuente.push(i.nombre.clone());
            c.claves_sin_fuente.push(clave.to_string());
            c.versiones_sin_fuente.push(i.version.clone().unwrap_or_default());
        }
    }
    let mut trios: Vec<_> = std::mem::take(&mut c.lista_sin_fuente)
        .into_iter()
        .zip(std::mem::take(&mut c.claves_sin_fuente))
        .zip(std::mem::take(&mut c.versiones_sin_fuente))
        .collect();
    trios.sort_by_key(|((n, _), _)| n.to_lowercase());
    for ((n, clave), version) in trios {
        c.lista_sin_fuente.push(n);
        c.claves_sin_fuente.push(clave);
        c.versiones_sin_fuente.push(version);
    }
    c
}

pub fn resumir(inventario: &[Instalado]) -> ResumenInventario {
    let mut ocultos = BTreeMap::new();
    let programas = || inventario.iter().filter(|i| i.origen != Origen::Driver);
    for m in programas().filter_map(|i| i.oculto) {
        *ocultos.entry(m).or_insert(0) += 1;
    }
    ResumenInventario {
        total: programas().count(),
        visibles: programas().filter(|i| i.oculto.is_none()).count(),
        drivers: inventario.iter().filter(|i| i.origen == Origen::Driver && i.oculto.is_none()).count(),
        ocultos,
    }
}
