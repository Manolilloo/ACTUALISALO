//! Deja el .winmd de WinGet junto al ejecutable: sin él la API falla con 0x80073D54.
fn main() {
    let origen = std::path::Path::new("../../recursos/Microsoft.Management.Deployment.winmd");
    println!("cargo:rerun-if-changed={}", origen.display());
    let salida = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let carpeta = salida.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()).unwrap();
    std::fs::copy(origen, carpeta.join("Microsoft.Management.Deployment.winmd")).unwrap();
}
