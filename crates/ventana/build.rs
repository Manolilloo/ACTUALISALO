//! Compila la interfaz y deja el .winmd de WinGet junto al ejecutable (sin él, 0x80073D54).
fn main() {
    // El icono del programa. Sale de `herramientas/logo.py`.
    let icono = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../recursos/logo/actualisalo.res");
    println!("cargo:rustc-link-arg-bins={}", icono.display());
    println!("cargo:rerun-if-changed={}", icono.display());
    let origen = std::path::Path::new("../../recursos/Microsoft.Management.Deployment.winmd");
    println!("cargo:rerun-if-changed={}", origen.display());
    let salida = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let carpeta = salida.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()).unwrap();
    std::fs::copy(origen, carpeta.join("Microsoft.Management.Deployment.winmd")).unwrap();
    slint_build::compile("ui/ventana.slint").unwrap();
}
