//! Textos en español. Viven en `textos/es.txt`, fuera del código.

use crate::modelo::*;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::OnceLock;

static FUENTE: &str = include_str!("../textos/es.txt");

fn tabla() -> &'static HashMap<&'static str, &'static str> {
    static T: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    T.get_or_init(|| {
        FUENTE
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim(), v.trim()))
            .collect()
    })
}

pub fn existe(clave: &str) -> bool {
    tabla().contains_key(clave)
}

/// Texto de una clave; si falta, la propia clave para que se note.
pub fn t(clave: &str) -> &str {
    tabla().get(clave).copied().unwrap_or(clave)
}

/// Sustituye `{0}`, `{1}`… por los datos. Los datos no se vuelven a interpretar.
pub fn con<S: AsRef<str>>(clave: &str, datos: &[S]) -> String {
    let mut salida = String::new();
    let mut resto = t(clave);
    while let Some(i) = resto.find('{') {
        salida.push_str(&resto[..i]);
        resto = &resto[i..];
        let Some(fin) = resto.find('}') else { break };
        match resto[1..fin].parse::<usize>().ok().and_then(|n| datos.get(n)) {
            Some(d) => salida.push_str(d.as_ref()),
            None => salida.push_str(&resto[..=fin]),
        }
        resto = &resto[fin + 1..];
    }
    salida + resto
}

/// Texto de un valor enumerado: `categoria.seguridad_critica`.
pub fn de_codigo(grupo: &str, valor: &impl Serialize) -> String {
    let codigo = serde_json::to_value(valor).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    t(&format!("{grupo}.{codigo}")).to_string()
}

pub fn aviso(a: &Aviso) -> String {
    con(&format!("aviso.{}", a.codigo), &a.datos)
}

pub fn estado_proveedor(i: &InformeProveedor) -> String {
    let n = &i.nombre;
    match &i.estado {
        EstadoProveedor::Pendiente => con("proveedor.pendiente", &[n]),
        EstadoProveedor::Correcto { reutilizado: false, .. } => con("proveedor.correcto", &[n]),
        EstadoProveedor::Correcto { momento, .. } => con("proveedor.reutilizado", &[n, &crate::util::fecha_y_hora(*momento)]),
        EstadoProveedor::NoAplica => con("proveedor.no_aplica", &[n]),
        EstadoProveedor::Fallido { motivo } => con("proveedor.fallido", &[n, &aviso(motivo)]),
        EstadoProveedor::TiempoAgotado => con("proveedor.tiempo_agotado", &[n]),
        EstadoProveedor::Cancelado => con("proveedor.cancelado", &[n]),
        EstadoProveedor::NoConsultado => con("proveedor.no_consultado", &[n]),
    }
}

/// «X comprobados, Y sin fuente de actualización, Z dudosos…». Nunca dice que todo está al día si
/// queda algo sin comprobar.
pub fn cobertura(r: &Resultado) -> String {
    let c = &r.cobertura;
    let mut partes = vec![con("cobertura.base", &[c.comprobados.to_string(), c.sin_fuente.to_string(), c.dudosos.to_string()])];
    if c.sin_comprobar > 0 {
        partes.push(con("cobertura.sin_comprobar", &[c.sin_comprobar.to_string()]));
    }
    if c.drivers_comprobados > 0 {
        partes.push(con("cobertura.drivers", &[c.drivers_comprobados.to_string()]));
    }
    if c.drivers_sin_comprobar > 0 {
        partes.push(con("cobertura.drivers_sin", &[c.drivers_sin_comprobar.to_string()]));
    }
    // Cancelar no es un fallo, y mientras falte alguien no se puede decir que nadie ha fallado.
    let (cancelados, fallos): (Vec<_>, Vec<_>) = r.proveedores.iter().filter(|p| p.estado.es_fallo()).partition(|p| p.estado == EstadoProveedor::Cancelado);
    for (clave, quienes) in [("cobertura.fallos", &fallos), ("cobertura.cancelados", &cancelados)] {
        if !quienes.is_empty() {
            partes.push(con(clave, &[quienes.iter().map(|p| p.nombre.as_str()).collect::<Vec<_>>().join(", ")]));
        }
    }
    if !r.proveedores.iter().any(|p| p.estado.sin_respuesta()) {
        partes.push(t("cobertura.sin_fallos").into());
    }
    if r.todo_al_dia() {
        partes.insert(0, t("cobertura.todo").into());
    }
    partes.join(" · ")
}

/// Lo mismo en una línea, para tenerlo siempre a la vista. Con la misma regla: si falta algo, lo dice.
pub fn cobertura_corta(r: &Resultado) -> String {
    let c = &r.cobertura;
    let mut partes = vec![con("cobertura.base", &[c.comprobados.to_string(), c.sin_fuente.to_string(), c.dudosos.to_string()])];
    for (clave, n) in [("cobertura.sin_comprobar", c.sin_comprobar), ("cobertura.drivers_sin", c.drivers_sin_comprobar)] {
        if n > 0 {
            partes.push(con(clave, &[n.to_string()]));
        }
    }
    if r.todo_al_dia() {
        partes.insert(0, t("cobertura.todo").into());
    }
    partes.join(", ")
}

/// Cómo va o cómo ha acabado una orden, con su porqué.
pub fn marcha(paso: crate::actualizar::diario::Paso, porcentaje: Option<u8>, fin: Option<&crate::actualizar::Fin>) -> String {
    match (fin, porcentaje) {
        (Some(f), _) => std::iter::once(de_codigo("desenlace", &f.desenlace)).chain(f.motivo.iter().chain(&f.avisos).map(aviso)).collect::<Vec<_>>().join(". "),
        (None, Some(p)) => format!("{} {p} %", de_codigo("paso", &paso)),
        (None, None) => de_codigo("paso", &paso),
    }
}

pub fn tamano(bytes: u64) -> String {
    let (mut v, mut u) = (bytes as f64, 0);
    let unidades = ["B", "KB", "MB", "GB", "TB"];
    while v >= 1024.0 && u + 1 < unidades.len() {
        v /= 1024.0;
        u += 1;
    }
    let decimales = usize::from(u > 1);
    format!("{v:.decimales$} {}", unidades[u]).replace('.', ",")
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn sustituye_sin_reinterpretar() {
        assert_eq!(con("no.existe {0} {1}", &["{1}", "b"]), "no.existe {1} b");
        assert_eq!(con("x {9} {", &["a"]), "x {9} {");
    }

    /// Todo código de aviso que aparece en el código fuente tiene texto.
    #[test]
    fn no_faltan_textos() {
        let mut fuentes = String::new();
        let mut pendientes = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(d) = pendientes.pop() {
            for e in std::fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    pendientes.push(p);
                } else {
                    let s = std::fs::read_to_string(p).unwrap();
                    fuentes.push_str(s.split("#[cfg(test)]").next().unwrap());
                }
            }
        }
        let mut n = 0;
        for marca in ["Aviso::new(\"", "Aviso::con(\"", "dudoso(\""] {
            for trozo in fuentes.split(marca).skip(1) {
                let codigo = trozo.split('"').next().unwrap();
                assert!(existe(&format!("aviso.{codigo}")), "falta aviso.{codigo}");
                n += 1;
            }
        }
        assert!(n > 20);
    }

    #[test]
    fn enumerados_con_texto() {
        use {Categoria::*, MotivoOculto::*};
        for c in [SeguridadCritica, Importante, Recomendada, Opcional, Beta, Categoria::Firmware, Manual, NoCompatible] {
            assert!(!de_codigo("categoria", &c).contains('.'));
        }
        for m in [ComponenteSistema, ParteDeOtro, Parche, Framework, JuegoDeLauncher, SinNombre] {
            assert!(!de_codigo("oculto", &m).contains('.'));
        }
        for r in [Riesgo::Bajo, Riesgo::Medio, Riesgo::Alto] {
            assert!(!de_codigo("riesgo", &r).contains('.'));
        }
    }

    #[test]
    fn tamanos() {
        assert_eq!(tamano(500), "500 B");
        assert_eq!(tamano(1_116_691_497), "1,0 GB");
    }
}
