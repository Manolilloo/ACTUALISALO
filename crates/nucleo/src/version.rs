//! Lectura y comparación de versiones. Ante la duda, «no comparable»: nunca se inventa un orden.

/// Una versión tal como la da una fuente.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lectura {
    Exacta(Version),
    /// WinGet devuelve «< x» cuando solo sabe que lo instalado es anterior a x.
    MenorQue(Version),
    MayorQue(Version),
    Desconocida,
    /// Hay texto, pero no se entiende.
    Ilegible,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// Rama escrita delante, como `py310` en `py310_25.1.1-2`.
    pub rama: Option<String>,
    pub partes: Vec<u64>,
    pub revision: Vec<u64>,
    pub previa: bool,
    pub sufijo: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparacion {
    Igual,
    /// La disponible es posterior y de la misma rama.
    HayNueva,
    /// Lo instalado es más nuevo que el catálogo.
    InstaladaMasNueva,
    SaltoDeRama,
    NoComparable,
}

const PREVIAS: [&str; 9] = ["alpha", "beta", "rc", "pre", "preview", "dev", "nightly", "canary", "insider"];

/// Para las fuentes que solo dan la última versión: se ofrece salvo que ya se tenga esa o una más nueva.
/// Si no se puede comparar, se ofrece y la evaluación decide.
pub fn la_ofrece(instalada: Option<&str>, disponible: Option<&str>) -> bool {
    match (instalada.map(leer), disponible.map(leer)) {
        (Some(Lectura::Exacta(a)), Some(Lectura::Exacta(b))) => !matches!(comparar(&a, &b, ""), Comparacion::Igual | Comparacion::InstaladaMasNueva),
        _ => true,
    }
}

pub fn leer(texto: &str) -> Lectura {
    let t = texto.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("unknown") {
        return Lectura::Desconocida;
    }
    let (marca, resto) = match t.as_bytes()[0] {
        b'<' => (-1, t[1..].trim_start()),
        b'>' => (1, t[1..].trim_start()),
        _ => (0, t),
    };
    match (interpretar(resto), marca) {
        (None, _) => Lectura::Ilegible,
        (Some(v), -1) => Lectura::MenorQue(v),
        (Some(v), 1) => Lectura::MayorQue(v),
        (Some(v), _) => Lectura::Exacta(v),
    }
}

fn interpretar(texto: &str) -> Option<Version> {
    if texto.len() > 128 || !texto.is_ascii() {
        return None;
    }
    let mut t = texto.trim();
    // «ad 9.0.17», «v1.2», «Version 3.4»
    if let Some((palabra, resto)) = t.split_once(' ') {
        if palabra.bytes().all(|b| b.is_ascii_alphabetic()) && empieza_en_cifra(resto.trim_start()) {
            t = resto.trim_start();
        }
    }
    if let Some(r) = t.strip_prefix(['v', 'V']) {
        if empieza_en_cifra(r) {
            t = r;
        }
    }
    let mut rama = None;
    if let Some((a, b)) = t.split_once('_') {
        let letras = a.trim_end_matches(|c: char| c.is_ascii_digit());
        if !letras.is_empty() && letras.len() < a.len() && letras.bytes().all(|c| c.is_ascii_alphabetic()) && empieza_en_cifra(b) {
            rama = Some(a.to_ascii_lowercase());
            t = b;
        }
    }
    if !empieza_en_cifra(t) {
        return None;
    }
    let corte = t.find(|c: char| !c.is_ascii_alphanumeric() && c != '.').unwrap_or(t.len());
    let (principal, cola) = t.split_at(corte);

    let mut partes = vec![];
    let mut sufijo = String::new();
    let trozos: Vec<&str> = principal.split('.').collect();
    for (i, s) in trozos.iter().enumerate() {
        let cifras = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if cifras > 0 {
            partes.push(s[..cifras].parse().ok()?);
        }
        if cifras < s.len() || s.is_empty() {
            // Letras: solo se admiten en el último trozo (hash, «rc1», «b2»).
            if i + 1 != trozos.len() || s.is_empty() {
                return None;
            }
            sufijo = s[cifras..].to_ascii_lowercase();
        }
    }

    let mut revision = vec![];
    let cola = cola.split('+').next().unwrap_or("").trim();
    if !cola.is_empty() {
        let c = &cola[1..];
        if cola.starts_with('-') && !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            for s in c.split('.') {
                revision.push(s.parse().ok()?);
            }
        } else {
            if !sufijo.is_empty() {
                sufijo.push(' ');
            }
            sufijo.push_str(&cola.to_ascii_lowercase());
        }
    }
    let previa = sufijo
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|p| PREVIAS.contains(&p))
        // «3.14.0b2», «1.0a1»
        || matches!(sufijo.as_bytes(), [b'a' | b'b', r @ ..] if !r.is_empty() && r.iter().all(u8::is_ascii_digit));
    Some(Version { rama, partes, revision, previa, sufijo: (!sufijo.is_empty()).then_some(sufijo) })
}

fn empieza_en_cifra(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_digit)
}

fn ordenar(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let n = a.len().max(b.len());
    let en = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    (0..n).map(|i| en(a, i).cmp(&en(b, i))).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
}

impl Version {
    /// Orden dentro del mismo esquema de numeración.
    fn orden(&self, otra: &Self) -> std::cmp::Ordering {
        ordenar(&self.partes, &otra.partes)
            .then(otra.previa.cmp(&self.previa))
            .then_with(|| ordenar(&self.revision, &otra.revision))
    }

    /// A esta versión le faltan dos cifras o más de la otra, y en las que tiene coinciden.
    /// Con una sola no basta: «9.1» → «9.1.1» es una actualización corriente.
    pub fn es_resumen_de(&self, otra: &Self) -> bool {
        self.partes.len() + 2 <= otra.partes.len() && otra.empieza_por(&self.partes)
    }

    fn empieza_por(&self, prefijo: &[u64]) -> bool {
        prefijo.iter().enumerate().all(|(i, p)| self.partes.get(i).copied().unwrap_or(0) == *p)
    }
}

/// Números principales que suben con cada publicación (navegadores) y por eso no indican rama.
fn numeracion_continua(n: u64) -> bool {
    n >= 50
}
fn es_anio(n: u64) -> bool {
    (1990..=2100).contains(&n)
}

/// Compara lo instalado con lo disponible. `nombre` es el nombre de lo instalado: si lleva la rama
/// («MySQL Server 8.0»), salir de ella es un salto.
pub fn comparar(instalada: &Version, disponible: &Version, nombre: &str) -> Comparacion {
    use std::cmp::Ordering::*;
    use Comparacion::*;

    match (&instalada.rama, &disponible.rama) {
        (Some(a), Some(b)) if a != b => return SaltoDeRama,
        (Some(_), None) | (None, Some(_)) => return NoComparable,
        _ => {}
    }
    let (a, b) = (instalada.partes[0], disponible.partes[0]);
    if a != b {
        if es_anio(a) != es_anio(b) {
            return NoComparable;
        }
        let continua = numeracion_continua(a) && numeracion_continua(b);
        if b < a {
            // Un catálogo oficial no suele ir una versión principal entera por detrás:
            // casi siempre son dos numeraciones distintas (Discord, Razer Synapse).
            return if continua { InstaladaMasNueva } else { NoComparable };
        }
        if !continua {
            return if b - a > 10 { NoComparable } else { SaltoDeRama };
        }
    }
    match instalada.orden(disponible) {
        Greater => InstaladaMasNueva,
        Less if sale_de_la_rama_del_nombre(instalada, disponible, nombre) => SaltoDeRama,
        Less => HayNueva,
        Equal => match (&instalada.sufijo, &disponible.sufijo) {
            (Some(x), Some(y)) if x != y => NoComparable,
            _ => Igual,
        },
    }
}

/// «MySQL Server 8.0» con la 8.0.46 instalada: «8.0» es la rama. En «WinRAR 7.13» con la 7.13.0,
/// en cambio, es la versión completa y no dice nada de ramas.
fn sale_de_la_rama_del_nombre(inst: &Version, disp: &Version, nombre: &str) -> bool {
    nombre
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter(|t| t.contains('.'))
        .filter_map(|t| t.split('.').map(|s| s.parse().ok()).collect::<Option<Vec<u64>>>())
        .any(|rama| {
            rama.len() < inst.partes.len()
                && inst.empieza_por(&rama)
                && inst.partes[rama.len()..].iter().any(|p| *p != 0)
                && !disp.empieza_por(&rama)
        })
}

/// `2.46.7`: lo único que se admite para formar direcciones.
pub fn tres_cifras(v: &str) -> bool {
    let p: Vec<&str> = v.split('.').collect();
    p.len() == 3 && p.iter().all(|x| (1..=5).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit()))
}

/// ¿Está `version` dentro de lo que el usuario ha fijado? `8.0` y `8.0.*` admiten 8.0.x.
pub fn dentro_de(version: &str, patron: &str) -> bool {
    let patron = patron.trim().trim_end_matches('*').trim_end_matches('.');
    match (leer(version), leer(patron)) {
        (Lectura::Exacta(v), Lectura::Exacta(p)) => v.rama == p.rama && v.empieza_por(&p.partes),
        _ => false,
    }
}

#[cfg(test)]
mod pruebas {
    use super::{Comparacion::*, *};

    fn v(s: &str) -> Version {
        match leer(s) {
            Lectura::Exacta(v) => v,
            x => panic!("{s}: {x:?}"),
        }
    }
    fn c(a: &str, b: &str) -> Comparacion {
        comparar(&v(a), &v(b), "")
    }

    #[test]
    fn lee_formatos_reales() {
        assert_eq!(v("ad 9.0.17").partes, [9, 0, 17]);
        assert_eq!(v("v1.2").partes, [1, 2]);
        assert_eq!(v("2026.08.19").partes, [2026, 8, 19]);
        assert_eq!(v("26.3.2-3").revision, [3]);
        let m = v("py310_25.1.1-2");
        assert_eq!((m.rama.as_deref(), &m.partes[..], &m.revision[..]), (Some("py310"), &[25, 1, 1][..], &[2][..]));
        let s = v("1.3.13.2972.g6a2b09afd11e");
        assert_eq!((&s.partes[..], s.previa), (&[1, 3, 13, 2972][..], false));
        assert!(!v("2026.1215.0-lazer").previa);
        assert!(v("3.14.0rc1").previa && v("3.14.0b2").previa && v("2.0-beta.3").previa && v("1.0 preview").previa);
    }

    #[test]
    fn no_inventa_lo_que_no_entiende() {
        for s in ["N-126374-g089a48eb36-20260831", "final", "1..2", "1.a.3", "ad", "versión 2", "99999999999999999999999.1", "_1.2", "."] {
            assert_eq!(leer(s), Lectura::Ilegible, "{s}");
        }
        assert_eq!(leer("Unknown"), Lectura::Desconocida);
        assert_eq!(leer("  "), Lectura::Desconocida);
        assert!(matches!(leer("< 26.10.0.1"), Lectura::MenorQue(_)));
        assert!(matches!(leer("> 2025.3"), Lectura::MayorQue(_)));
    }

    #[test]
    fn misma_rama() {
        assert_eq!(c("2.45.1", "2.56.1.2"), HayNueva);
        assert_eq!(c("1.2.9", "1.2.10"), HayNueva);
        assert_eq!(c("ad 9.0.17", "9.8.5"), HayNueva);
        assert_eq!(c("2026.429.0", "2026.1215.0-lazer"), HayNueva);
        assert_eq!(c("2025.2.0", "2026.4.1"), HayNueva);
        assert_eq!(c("148.0.1", "159.0.2"), HayNueva);
        assert_eq!(c("3.0.0rc1", "3.0.0"), HayNueva);
        assert_eq!(c("26.3.2-3", "26.3.2-4"), HayNueva);
        assert_eq!(c("7.13", "7.13.0"), Igual);
        assert_eq!(c("1.0.0.gabcdef1", "1.0.0.gabcdef2"), NoComparable);
    }

    #[test]
    fn instalada_mas_nueva() {
        assert_eq!(c("26.228.1122", "26.213.1101"), InstaladaMasNueva);
        assert_eq!(c("159.1.101.66", "158.1.99.4"), InstaladaMasNueva);
        assert_eq!(c("2.0.250617", "2.0"), InstaladaMasNueva);
    }

    #[test]
    fn numeraciones_distintas() {
        assert_eq!(c("2.0.101652", "1.0.9274"), NoComparable);
        assert_eq!(c("4.0.896", "2.6.0.890"), NoComparable);
        assert_eq!(c("25.2.0", "2026.4.1"), NoComparable);
        assert_eq!(c("8.0.47", "26.10.0.1"), NoComparable);
        assert_eq!(c("py310_25.1", "26.1"), NoComparable);
    }

    #[test]
    fn saltos_de_rama() {
        assert_eq!(c("12.9", "13.5"), SaltoDeRama);
        assert_eq!(c("py310_25.1.1-2", "py314_26.10.0-0"), SaltoDeRama);
        assert_eq!(comparar(&v("8.0.46"), &v("8.4.9"), "MySQL Server 8.0"), SaltoDeRama);
        assert_eq!(comparar(&v("8.0.46"), &v("8.0.47"), "MySQL Server 8.0"), HayNueva);
        // El nombre lleva la versión entera, no la rama.
        assert_eq!(comparar(&v("7.13.0"), &v("7.30.0"), "WinRAR 7.13 (64-bit)"), HayNueva);
        assert_eq!(comparar(&v("26.3.2-3"), &v("26.9.4-2"), "Miniforge3 26.3.2-3 (Python 3.13.13 64-bit)"), HayNueva);
    }

    #[test]
    fn versiones_fijadas() {
        assert!(dentro_de("8.0.47", "8.0") && dentro_de("8.0.47", "8.0.*"));
        assert!(!dentro_de("8.4.9", "8.0.*") && !dentro_de("80.1", "8"));
        assert!(!dentro_de("loquesea", "8"));
    }
}
