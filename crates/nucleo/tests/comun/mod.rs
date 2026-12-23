#![allow(dead_code)]
use nucleo::evaluacion::{evaluar, Parcial};
use nucleo::modelo::*;
use std::collections::HashSet;
use std::path::PathBuf;

/// Carpeta temporal propia de cada prueba; se borra al terminar.
pub struct Temporal(pub PathBuf);

impl Temporal {
    pub fn new(nombre: &str) -> Self {
        let p = std::env::temp_dir().join(format!("actualisalo-prueba-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for Temporal {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn programa(codigo: &str, nombre: &str, version: &str, fabricante: &str) -> Instalado {
    Instalado {
        clave: format!("hklm64:{}", codigo.to_lowercase()),
        nombre: nombre.into(),
        version: (!version.is_empty()).then(|| version.into()),
        version_del_ejecutable: false,
        fabricante: (!fabricante.is_empty()).then(|| fabricante.into()),
        origen: Origen::Registro,
        ambito: Ambito::Equipo,
        gestor: Gestor::Instalador,
        codigo: Some(codigo.to_lowercase()),
        familia: None,
        oculto: None,
        duplicados: vec![],
    }
}

pub fn appx(familia: &str, nombre: &str, version: &str, gestor: Gestor) -> Instalado {
    Instalado {
        clave: format!("appx:{familia}"),
        origen: Origen::Appx,
        ambito: Ambito::Usuario,
        gestor,
        codigo: None,
        familia: Some(familia.to_lowercase()),
        ..programa("x", nombre, version, "")
    }
}

/// Candidato como los que da WinGet para algo instalado con ese código.
pub fn candidato(id: &str, codigo: &str, instalada: &str, disponible: &str, ofrecida: bool) -> Candidato {
    Candidato {
        id: id.into(),
        nombre: id.split_once('.').map(|(_, n)| n).unwrap_or(id).into(),
        fabricante: None,
        clave_instalado: None,
        codigos: if codigo.is_empty() { vec![] } else { vec![codigo.to_lowercase()] },
        familias: vec![],
        version_instalada: (!instalada.is_empty()).then(|| instalada.into()),
        version_disponible: (!disponible.is_empty()).then(|| disponible.into()),
        ofrecida,
        decide_el_proveedor: false,
        tipo: Tipo::Programa,
        categoria: Categoria::Recomendada,
        salto_de_rama: false,
        accion: Accion::Actualizar,
        ancla: None,
        avisos: vec![],
        detalle: Detalle { compatible: Some(true), ..Default::default() },
    }
}

pub fn de_familia(mut c: Candidato, familia: &str) -> Candidato {
    c.codigos.clear();
    c.familias = vec![familia.to_lowercase()];
    c
}

pub fn parcial(id: &str, estado: EstadoProveedor, respuesta: Option<Respuesta>, le_corresponden: &[&Instalado]) -> Parcial {
    Parcial {
        informe: InformeProveedor { id: id.into(), nombre: id.into(), estado, milisegundos: None, abre_app: None, avisos: vec![] },
        respuesta,
        le_corresponden: le_corresponden.iter().map(|i| i.clave.clone()).collect::<HashSet<_>>(),
    }
}

pub fn bien() -> EstadoProveedor {
    EstadoProveedor::Correcto { momento: 0, reutilizado: false }
}

/// Respuesta de WinGet sobre un inventario, con las políticas por defecto.
pub fn con_winget(inventario: &[Instalado], candidatos: Vec<Candidato>) -> Resultado {
    let todos: Vec<_> = inventario.iter().collect();
    resultado(inventario, &[parcial("winget", bien(), Some(Respuesta { candidatos, ..Default::default() }), &todos)])
}

pub fn resultado(inventario: &[Instalado], parciales: &[Parcial]) -> Resultado {
    let (filas, apartadas, cobertura) = evaluar(inventario, parciales);
    let mut r = Resultado {
        formato: FORMATO,
        inicio: 0,
        fin: Some(0),
        estado: EstadoBusqueda::Completa,
        filas,
        apartadas,
        proveedores: parciales.iter().map(|p| p.informe.clone()).collect(),
        cobertura,
        inventario: nucleo::evaluacion::resumir(inventario),
        avisos: vec![],
    };
    nucleo::politicas::aplicar(&mut r, &Default::default(), &Default::default(), 1_800_000_000);
    r
}

pub fn motivo(f: &Fila) -> &str {
    f.apartada_por_usuario.as_ref().or(f.motivo.as_ref()).map(|m| m.codigo.as_str()).unwrap_or("")
}
