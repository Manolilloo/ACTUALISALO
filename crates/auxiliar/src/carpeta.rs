//! Carpeta donde solo pueden escribir los administradores. Ahí se descarga, se comprueba y se ejecuta.

use std::path::{Path, PathBuf};
use windows::core::{w, GUID, HSTRING};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::CreateDirectoryW;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

const PREFIJO: &str = "ACTUALISALO-temporal-";

pub struct Protegida(PathBuf);

impl Protegida {
    pub fn crear() -> Option<Self> {
        let base = unsafe {
            // Por la API: las variables de entorno las puede cambiar el usuario.
            let p = SHGetKnownFolderPath(&FOLDERID_ProgramData, KF_FLAG_DEFAULT, None).ok()?;
            let t = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as _));
            PathBuf::from(t?)
        };
        limpiar(&base);
        let ruta = base.join(format!("{PREFIJO}{:032x}", GUID::new().ok()?.to_u128()));
        unsafe {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"), SDDL_REVISION_1, &mut sd, None).ok()?;
            let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
            // Falla si ya existe: nunca se usa una carpeta que haya podido preparar otro.
            let r = CreateDirectoryW(&HSTRING::from(ruta.as_os_str()), Some(&sa));
            LocalFree(Some(HLOCAL(sd.0)));
            r.ok()?;
        }
        Some(Self(ruta))
    }
    pub fn ruta(&self) -> &Path {
        &self.0
    }
}

impl Drop for Protegida {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Restos de un apagón. Solo hay un auxiliar a la vez, así que no son de nadie. `remove_dir_all` no
/// sigue enlaces.
fn limpiar(base: &Path) {
    for e in std::fs::read_dir(base).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(PREFIJO) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}
