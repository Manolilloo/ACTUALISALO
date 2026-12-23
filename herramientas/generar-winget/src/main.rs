//! Regenera crates/winget-com/src/lib.rs a partir del .winmd de WinGet.
//! Uso: cargo run -- <winmd> <salida.rs>
//!
//! Las funciones que instalan, descargan, reparan o cambian orígenes se dejan privadas:
//! desde aquí nadie puede llamarlas ni por error.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let tipos = [
        "PackageManager", "PredefinedPackageCatalog", "PackageCatalogReference", "PackageCatalog",
        "PackageCatalogInfo", "ConnectResult", "ConnectResultStatus", "CreateCompositePackageCatalogOptions",
        "CompositeSearchBehavior", "FindPackagesOptions", "FindPackagesResult", "FindPackagesResultStatus",
        "MatchResult", "CatalogPackage", "PackageVersionInfo", "PackageVersionId",
        "PackageVersionMetadataField", "CatalogPackageMetadata", "LocalPackageCatalog",
        "PackageMatchFilter", "PackageMatchField", "PackageFieldMatchOption",
    ];
    let mut b = windows_bindgen::builder();
    b.input(&a[0]).input_default();
    for t in tipos {
        b.filter(&format!("Microsoft.Management.Deployment.{t}"));
    }
    b.full().output(&a[1]).write();

    let mut codigo = std::fs::read_to_string(&a[1]).unwrap();
    for f in ["Install", "Upgrade", "Uninstall", "Download", "Repair", "AddPackageCatalog", "RemovePackageCatalog", "EditPackageCatalog", "GetInstallProgress", "GetUninstallProgress", "GetDownloadProgress"] {
        let exacta = if f.starts_with("Get") || f.ends_with("Catalog") { f.to_string() } else { format!("{f}PackageAsync") };
        assert!(codigo.contains(&format!("pub fn {exacta}")), "no encontrada: {exacta}");
        codigo = codigo.replace(&format!("pub fn {exacta}"), &format!("fn {exacta}"));
    }
    let cabecera = "// Generado por herramientas/generar-winget. No editar a mano.\n\
        #![allow(non_snake_case, non_camel_case_types, non_upper_case_globals, dead_code, clippy::all)]\n";
    std::fs::write(&a[1], format!("{cabecera}{codigo}")).unwrap();
}
