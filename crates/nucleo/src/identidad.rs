//! Une lo que dicen distintas fuentes sobre un mismo producto y mide cuánto fiarse de la unión.

use crate::modelo::*;
use crate::version::{comparar, leer, Comparacion, Lectura};

/// Nombre comparable: sin mayúsculas, marcas, arquitectura, versión ni signos.
pub fn normalizar(nombre: &str) -> String {
    let mut limpio = String::with_capacity(nombre.len());
    let mut nivel = 0;
    for c in nombre.to_lowercase().chars() {
        match c {
            '(' | '[' => nivel += 1,
            ')' | ']' => nivel = (nivel - 1).max(0),
            _ if nivel > 0 => {}
            '®' | '™' | '©' => {}
            c if c.is_alphanumeric() || c == '.' || c == '+' || c == '#' => limpio.push(c),
            _ => limpio.push(' '),
        }
    }
    limpio
        .split_whitespace()
        .filter(|p| !matches!(*p, "x64" | "x86" | "64" | "32" | "bit" | "win64" | "win32" | "amd64"))
        .filter(|p| {
            // Números de versión con punto, no nombres como «7zip» o «2022».
            let p = p.strip_prefix('v').unwrap_or(p);
            !(p.contains('.') && p.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalizar_fabricante(f: &str) -> String {
    normalizar(f)
        .split(' ')
        .map(|p| p.trim_matches('.'))
        .filter(|p| !matches!(*p, "inc" | "llc" | "ltd" | "gmbh" | "corporation" | "corp" | "co" | "s.l" | "ab" | "the" | "limited" | ""))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn mismo_fabricante(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            let a = normalizar_fabricante(a);
            !a.is_empty() && a == normalizar_fabricante(b)
        }
        _ => false,
    }
}

fn misma_version(a: &Option<String>, b: &Option<String>) -> bool {
    match (a.as_deref().map(leer), b.as_deref().map(leer)) {
        (Some(Lectura::Exacta(x)), Some(Lectura::Exacta(y))) => comparar(&x, &y, "") == Comparacion::Igual,
        _ => a == b,
    }
}

/// Junta las entradas repetidas del inventario. Dos versiones distintas, o x86 y x64, nunca son un
/// duplicado: Visual C++, .NET y los SDK conviven instalados en paralelo.
pub fn unir_duplicados(inventario: Vec<Instalado>) -> Vec<Instalado> {
    let mut salida: Vec<Instalado> = Vec::with_capacity(inventario.len());
    for i in inventario {
        let repetido = salida.iter_mut().find(|o| {
            o.origen == i.origen && o.ambito == i.ambito && o.oculto == i.oculto && misma_version(&o.version, &i.version) && {
                let mismo_codigo = match i.origen {
                    Origen::Driver => o.familia.is_some() && o.familia == i.familia,
                    _ => (o.codigo.is_some() && o.codigo == i.codigo) || (o.familia.is_some() && o.familia == i.familia),
                };
                let mismo_nombre = i.oculto.is_none()
                    && i.origen == Origen::Registro
                    && i.version.is_some()
                    && o.nombre.eq_ignore_ascii_case(&i.nombre)
                    && mismo_fabricante(&o.fabricante, &i.fabricante);
                mismo_codigo || mismo_nombre
            }
        });
        match repetido {
            Some(o) => o.duplicados.push(i.clave),
            None => salida.push(i),
        }
    }
    salida
}

/// Busca la instalación a la que se refiere un candidato, de la señal más fiable a la menos.
pub fn buscar<'a>(c: &Candidato, inventario: &'a [Instalado]) -> Option<(&'a Instalado, Confianza)> {
    if let Some(clave) = &c.clave_instalado {
        if let Some(i) = inventario.iter().find(|i| i.clave == *clave || i.duplicados.contains(clave)) {
            return Some((i, Confianza::CodigoDeProducto));
        }
    }
    let igual = |lista: &[String], valor: &Option<String>| valor.as_ref().is_some_and(|v| lista.iter().any(|x| x.eq_ignore_ascii_case(v)));
    let exactos: Vec<_> = inventario.iter().filter(|i| igual(&c.codigos, &i.codigo) || igual(&c.familias, &i.familia)).collect();
    if let Some(primero) = exactos.first() {
        // El mismo código puede estar en dos vistas del registro: decide la versión.
        let mejor = exactos.iter().find(|i| misma_version(&i.version, &c.version_instalada)).unwrap_or(primero);
        return Some((mejor, Confianza::CodigoDeProducto));
    }
    let nombre = normalizar(&c.nombre);
    if nombre.is_empty() {
        return None;
    }
    let mut por_nombre = inventario.iter().filter(|i| i.origen != Origen::Driver && i.oculto.is_none() && normalizar(&i.nombre) == nombre);
    let primero = por_nombre.next()?;
    let resto: Vec<_> = por_nombre.collect();
    // Con varias instalaciones del mismo nombre solo vale la que coincide también en versión.
    let elegido = if resto.is_empty() {
        primero
    } else {
        std::iter::once(primero).chain(resto).find(|i| i.version.is_some() && misma_version(&i.version, &c.version_instalada))?
    };
    let confianza = if mismo_fabricante(&elegido.fabricante, &c.fabricante) { Confianza::NombreYFabricante } else { Confianza::SoloNombre };
    Some((elegido, confianza))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn normaliza_nombres() {
        assert_eq!(normalizar("WinRAR 7.13 (64-bit)"), "winrar");
        assert_eq!(normalizar("Java(TM) SE Development Kit 25 (64-bit)"), "java se development kit 25");
        assert_eq!(normalizar("Microsoft® Visual C++ 2013"), "microsoft visual c++ 2013");
        assert_ne!(normalizar("Build Tools 2019"), normalizar("Build Tools 2022"));
    }

    #[test]
    fn normaliza_fabricantes() {
        let f = |s: &str| Some(s.to_string());
        assert!(mismo_fabricante(&f("Discord Inc."), &f("Discord, Inc")));
        assert!(!mismo_fabricante(&f("Discord Inc."), &f("Otro")));
        assert!(!mismo_fabricante(&f("Inc."), &f("Ltd")));
        assert!(!mismo_fabricante(&None, &None));
    }
}
