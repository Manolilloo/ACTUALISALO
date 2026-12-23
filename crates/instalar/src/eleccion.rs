//! Qué archivo de una versión publicada en GitHub sirve para actualizar. Sin red ni Windows: lo usan
//! la búsqueda (para saber si ofrecer el botón) y el auxiliar (que lo vuelve a mirar por su cuenta).
//!
//! Solo vale un instalador `.msi` o `.exe` de 64 bits, con la huella SHA-256 que publica GitHub y
//! descargado del propio proyecto. Si hay dudas entre dos, no se elige ninguno: se queda en aviso.

/// Mayor que esto no se baja.
pub const MAXIMO: u64 = 2 << 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archivo {
    pub nombre: String,
    /// Ruta dentro de `github.com`: `/autor/proyecto/releases/download/etiqueta/archivo`.
    pub ruta: String,
    /// En minúsculas, 64 cifras.
    pub sha256: String,
    pub tamano: u64,
    pub msi: bool,
}

/// `v1.2.3`, `release-1.2.3` → `1.2.3`.
pub fn version_de(etiqueta: &str) -> Option<String> {
    let v = etiqueta.trim_start_matches(|c: char| !c.is_ascii_digit());
    (!v.is_empty() && v.len() <= 64).then(|| v.to_string())
}

/// La última versión de verdad: sin borradores ni versiones de prueba.
pub fn version_publicada(j: &serde_json::Value) -> Option<String> {
    if j["draft"] != false || j["prerelease"] != false {
        return None;
    }
    version_de(j["tag_name"].as_str()?)
}

/// `msi`: el tipo de lo que hay instalado, si se sabe. Devuelve el archivo o el código del motivo.
pub fn elegir(j: &serde_json::Value, proyecto: &str, msi: Option<bool>) -> Result<Archivo, &'static str> {
    let prefijo = format!("https://github.com/{proyecto}/releases/download/");
    let mut puestos: Vec<(i32, &serde_json::Value)> = vec![];
    for a in j["assets"].as_array().into_iter().flatten() {
        let Some(nombre) = a["name"].as_str() else { continue };
        if let Some(p) = puntos(nombre, msi) {
            puestos.push((p, a));
        }
    }
    let mejor = puestos.iter().map(|(p, _)| *p).max().ok_or("github_sin_instalador")?;
    let mejores: Vec<_> = puestos.iter().filter(|(p, _)| *p == mejor).map(|(_, a)| *a).collect();
    let [a] = mejores[..] else { return Err("github_varios_instaladores") };

    let nombre = a["name"].as_str().unwrap_or_default().to_string();
    let url = a["browser_download_url"].as_str().unwrap_or_default();
    // Del propio proyecto y sin nada raro en la ruta.
    let ruta = url.strip_prefix("https://github.com").filter(|_| url.starts_with(&prefijo)).ok_or("github_sin_instalador")?;
    if !ruta.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-_.+%~".contains(&b)) || ruta.contains("..") {
        return Err("github_sin_instalador");
    }
    let sha256 = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(str::to_ascii_lowercase);
    let sha256 = sha256.filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).ok_or("github_sin_huella")?;
    let tamano = a["size"].as_u64().filter(|t| (1..=MAXIMO).contains(t)).ok_or("github_sin_instalador")?;
    Ok(Archivo { msi: nombre.to_ascii_lowercase().ends_with(".msi"), nombre, ruta: ruta.to_string(), sha256, tamano })
}

/// `None` si no sirve. Más puntos, más probable que sea el instalador de este equipo.
fn puntos(nombre: &str, msi: Option<bool>) -> Option<i32> {
    let n = nombre.to_ascii_lowercase();
    let es_msi = n.ends_with(".msi");
    if !es_msi && !n.ends_with(".exe") {
        return None;
    }
    let n = n.replace("x86_64", "x64").replace("x86-64", "x64");
    let trozos: Vec<&str> = n.trim_end_matches(".msi").trim_end_matches(".exe").split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
    let hay = |lista: &[&str]| trozos.iter().any(|t| lista.contains(t));
    // Otra plataforma, o algo que no es el instalador.
    if hay(&["arm", "arm64", "aarch64", "linux", "mac", "macos", "darwin", "osx", "debug", "dbg", "symbols", "pdb", "uninstall", "uninstaller", "portable", "cli"]) {
        return None;
    }
    let de64 = hay(&["x64", "amd64", "win64", "64bit"]);
    if hay(&["x86", "ia32", "i386", "i686", "32bit", "win32"]) && !de64 {
        return None;
    }
    let mut p = 0;
    if de64 {
        p += 2;
    }
    if hay(&["setup", "installer", "install"]) {
        p += 1;
    }
    if msi == Some(es_msi) {
        p += 3;
    }
    Some(p)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    fn archivo(nombre: &str) -> serde_json::Value {
        json!({ "name": nombre, "size": 1000, "digest": format!("sha256:{}", "a".repeat(64)), "browser_download_url": format!("https://github.com/autor/proyecto/releases/download/v1.0/{nombre}") })
    }
    fn version(nombres: &[&str]) -> serde_json::Value {
        json!({ "tag_name": "v1.0", "draft": false, "prerelease": false, "assets": nombres.iter().map(|n| archivo(n)).collect::<Vec<_>>() })
    }
    fn elige(nombres: &[&str], msi: Option<bool>) -> Result<String, &'static str> {
        elegir(&version(nombres), "autor/proyecto", msi).map(|a| a.nombre)
    }

    #[test]
    fn elige_el_instalador_de_64_bits() {
        assert_eq!(elige(&["App-1.0-arm64-setup.exe", "App-1.0-x64-setup.exe", "App-1.0-x86-setup.exe", "App-1.0.zip", "App-1.0.dmg"], None), Ok("App-1.0-x64-setup.exe".into()));
        assert_eq!(elige(&["app_1.0_x86_64-setup.exe", "app_1.0_x86_64.AppImage"], None), Ok("app_1.0_x86_64-setup.exe".into()));
        assert_eq!(elige(&["App-Setup-1.0.exe", "App-Portable-1.0.exe"], None), Ok("App-Setup-1.0.exe".into()));
        // Un 32 o un 64 sueltos son parte de la versión.
        assert_eq!(elige(&["App-Setup-1.32.64.exe"], None), Ok("App-Setup-1.32.64.exe".into()));
    }

    #[test]
    fn respeta_el_tipo_de_lo_instalado() {
        let ambos = ["App-1.0-x64.msi", "App-1.0-x64-setup.exe"];
        assert_eq!(elige(&ambos, Some(true)), Ok("App-1.0-x64.msi".into()));
        assert_eq!(elige(&ambos, Some(false)), Ok("App-1.0-x64-setup.exe".into()));
    }

    #[test]
    fn con_dudas_no_elige() {
        assert_eq!(elige(&["App-A.exe", "App-B.exe"], None), Err("github_varios_instaladores"));
        assert_eq!(elige(&["App.zip", "App-arm64.exe", "App-x86.exe"], None), Err("github_sin_instalador"));
        assert_eq!(elige(&[], None), Err("github_sin_instalador"));
    }

    #[test]
    fn exige_huella_y_que_sea_del_proyecto() {
        let mut v = version(&["App-setup.exe"]);
        v["assets"][0]["digest"] = serde_json::Value::Null;
        assert_eq!(elegir(&v, "autor/proyecto", None), Err("github_sin_huella"));
        let mut v = version(&["App-setup.exe"]);
        v["assets"][0]["browser_download_url"] = json!("https://github.com/otro/proyecto/releases/download/v1.0/App-setup.exe");
        assert_eq!(elegir(&v, "autor/proyecto", None), Err("github_sin_instalador"));
        let mut v = version(&["App-setup.exe"]);
        v["assets"][0]["browser_download_url"] = json!("https://github.com/autor/proyecto/releases/download/v1.0/../../x/App-setup.exe");
        assert_eq!(elegir(&v, "autor/proyecto", None), Err("github_sin_instalador"));
        let a = elegir(&version(&["App-setup.exe"]), "autor/proyecto", None).unwrap();
        assert_eq!(a.ruta, "/autor/proyecto/releases/download/v1.0/App-setup.exe");
        assert!(!a.msi);
    }

    #[test]
    fn solo_versiones_publicadas() {
        assert_eq!(version_publicada(&json!({ "tag_name": "release-2.7.0", "draft": false, "prerelease": false })), Some("2.7.0".into()));
        assert_eq!(version_publicada(&json!({ "tag_name": "v3.0", "draft": false, "prerelease": true })), None);
        assert_eq!(version_publicada(&json!({ "tag_name": "v3.0", "draft": true, "prerelease": false })), None);
    }
}
