fn main() {
    // Las DLL se buscan solo en System32, también las que se cargan antes de `main`.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    println!("cargo:rustc-link-arg-bins={}/auxiliar.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rerun-if-changed=auxiliar.res");
    // El mismo icono que la app: sale al pedir permiso.
    let icono = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../recursos/logo/actualisalo.res");
    println!("cargo:rustc-link-arg-bins={}", icono.display());
    println!("cargo:rerun-if-changed={}", icono.display());
}
