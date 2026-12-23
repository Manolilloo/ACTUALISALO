//! WinGet por su API COM. Nunca se lee el texto de `winget upgrade`.

use super::*;
use crate::util::{texto_de_error, Com};
use std::path::Path;
use windows::core::{Error, Interface, Result as R, GUID, HRESULT, HSTRING};
use windows::Win32::System::Com::*;
use winget_com as wg;

/// Identificadores de activación publicados por WinGet.
#[derive(Clone, Copy)]
pub struct Clases {
    gestor: GUID,
    buscar: GUID,
    combinar: GUID,
    filtro: GUID,
}

impl Default for Clases {
    fn default() -> Self {
        Self {
            gestor: GUID::from_u128(0xC53A4F16_787E_42A4_B304_29EFFB4BF597),
            buscar: GUID::from_u128(0x572DED96_9C60_4526_8F92_EE7D91D38C1A),
            combinar: GUID::from_u128(0x526534B8_7E46_47C8_8416_B1685C327D37),
            filtro: GUID::from_u128(0xD02C9DAF_99DC_429C_B503_4E504E4AB000),
        }
    }
}

#[derive(Default)]
pub struct Winget {
    pub clases: Clases,
    pub enlaces: Vec<crate::politicas::Enlace>,
}

impl Winget {
    /// Simula un equipo sin App Installer: las clases no están registradas.
    pub fn sin_app_installer() -> Self {
        let nada = GUID::from_u128(0xDEADBEEF_0000_4000_8000_000000000001);
        Self { clases: Clases { gestor: nada, buscar: nada, combinar: nada, filtro: nada }, enlaces: vec![] }
    }
}

impl Proveedor for Winget {
    fn ficha(&self) -> Ficha {
        Ficha {
            id: "winget",
            nombre: "WinGet",
            detecta: true,
            descarga: true,
            instala: true,
            elige_canal: false,
            abre_app: None,
            requiere_admin_para_buscar: false,
            limite: Duration::from_secs(60),
        }
    }

    fn le_corresponde(&self, i: &Instalado) -> bool {
        matches!(i.origen, Origen::Registro | Origen::Appx) && i.gestor == Gestor::Instalador
    }

    fn consultar(&self, inventario: &[Instalado], cancelar: &Cancelacion) -> Result<Respuesta, Fallo> {
        let _com = Com::iniciar();
        let propios: Vec<_> = inventario.iter().filter(|i| self.le_corresponde(i) && i.oculto.is_none() && codigo(i).is_some()).collect();
        // Lo que pregunta la segunda consulta no depende de la primera: a la vez se ahorra un segundo.
        let (r, parecidos) = std::thread::scope(|s| {
            let otra = s.spawn(|| {
                let _com = Com::iniciar();
                buscar_parecidos(&self.clases, &propios, cancelar)
            });
            let r = consultar(&self.clases, cancelar);
            (r, otra.join().unwrap_or_else(|_| Err(windows::Win32::Foundation::E_FAIL.into())))
        });
        let mut r = r.map_err(|e| Fallo::Error(explicar(&e)))?;
        let pendientes = sin_enlazar(&propios, inventario, &r.candidatos);
        // Si esta parte falla, lo ya encontrado sigue valiendo.
        let (mas, error) = match parecidos {
            Ok((combinado, parecidos)) => elegir(&pendientes, &parecidos, confirmador(&self.clases, &combinado, cancelar)),
            Err(e) => (vec![], Some(e)),
        };
        r.candidatos.extend(mas);
        if error.is_none() && self.enlaces.iter().any(|e| !e.winget.is_empty()) {
            match a_mano(&self.clases, &self.enlaces, inventario, &r.candidatos) {
                Ok(v) => r.candidatos.extend(v),
                Err(e) => r.avisos.push(Aviso::con("enlaces_sin_comprobar", texto_de_error(&e))),
            }
        }
        if cancelar.cancelado() {
            return Err(Aviso::new("cancelado").into());
        }
        if let Some(e) = error {
            r.avisos.push(Aviso::con("enlaces_sin_comprobar", texto_de_error(&e)));
        }
        match leer_pins(&ruta_pins()) {
            Ok(pins) => aplicar_pins(&mut r.candidatos, &pins),
            Err(_) => r.candidatos.iter_mut().for_each(|c| c.avisos.push(Aviso::new("pins_no_leidos"))),
        }
        Ok(r)
    }
}

/// Traduce el error de activación a algo que el usuario pueda arreglar.
pub fn explicar(e: &Error) -> Aviso {
    match e.code().0 as u32 {
        // Clase no registrada, servidor no encontrado, paquete no encontrado.
        0x8004_0154 | 0x8007_0002 | 0x8007_0003 | 0x8007_3CF1 => Aviso::new("winget_ausente"),
        // Fallo al arrancar el servidor o paquete dañado.
        0x8008_0005 | 0x8007_3D02 | 0x8007_3CF3 | 0x8007_3D0B | 0x8007_3D19 => Aviso::con("winget_danado", texto_de_error(e)),
        // Falta el archivo .winmd junto al ejecutable.
        0x8007_3D54 => Aviso::new("winget_sin_winmd"),
        _ => Aviso::con("winget_error", texto_de_error(e)),
    }
}

fn elevado() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool()
}

fn crear<T: Interface>(clase: &GUID) -> R<T> {
    // Elevado, COM ignora los registros hechos por un usuario normal salvo que se pida.
    let contexto = if elevado() { CLSCTX_LOCAL_SERVER | CLSCTX_ALLOW_LOWER_TRUST_REGISTRATION } else { CLSCTX_LOCAL_SERVER };
    unsafe { CoCreateInstance(clase, None, contexto) }
}

fn fallo(codigo: R<HRESULT>) -> Error {
    codigo.ok().filter(|c| c.is_err()).unwrap_or(windows::Win32::Foundation::E_FAIL).into()
}

fn catalogo_oficial(gestor: &wg::PackageManager) -> R<wg::PackageCatalogReference> {
    if cfg!(feature = "catalogo-pruebas") {
        return gestor.GetPackageCatalogByName(&HSTRING::from("pruebas"));
    }
    gestor.GetPredefinedPackageCatalog(wg::PredefinedPackageCatalog::OpenWindowsCatalog)
}

fn conectar(clases: &Clases, modo: wg::CompositeSearchBehavior) -> R<wg::PackageCatalog> {
    let gestor: wg::PackageManager = crear(&clases.gestor)?;
    let catalogo = catalogo_oficial(&gestor)?;
    let opciones: wg::CreateCompositePackageCatalogOptions = crear(&clases.combinar)?;
    opciones.Catalogs()?.Append(&catalogo)?;
    opciones.SetCompositeSearchBehavior(modo)?;
    abrir(&gestor.CreateCompositePackageCatalog(&opciones)?)
}

fn abrir(catalogo: &wg::PackageCatalogReference) -> R<wg::PackageCatalog> {
    let conexion = catalogo.Connect()?;
    if conexion.Status()? != wg::ConnectResultStatus::Ok {
        return Err(fallo(conexion.ExtendedErrorCode()));
    }
    conexion.PackageCatalog()
}

fn buscar(catalogo: &wg::PackageCatalog, opciones: &wg::FindPackagesOptions) -> R<windows_collections::IVectorView<wg::MatchResult>> {
    let hallazgos = catalogo.FindPackages(opciones)?;
    if hallazgos.Status()? != wg::FindPackagesResultStatus::Ok {
        return Err(fallo(hallazgos.ExtendedErrorCode()));
    }
    hallazgos.Matches()
}

fn consultar(clases: &Clases, cancelar: &Cancelacion) -> R<Respuesta> {
    let lista = buscar(&conectar(clases, wg::CompositeSearchBehavior::LocalCatalogs)?, &crear(&clases.buscar)?)?;
    let mut r = Respuesta::default();
    let mut ilegibles = 0;
    for n in 0..lista.Size()? {
        if cancelar.cancelado() {
            return Err(windows::Win32::Foundation::E_ABORT.into());
        }
        // Un paquete raro no estropea la consulta entera.
        match lista.GetAt(n).and_then(|m| m.CatalogPackage()).and_then(|p| candidato(&p)) {
            Ok(Some(c)) => r.candidatos.push(c),
            Ok(None) => {}
            Err(_) => ilegibles += 1,
        }
    }
    if ilegibles > 0 {
        r.avisos.push(Aviso::con("paquetes_ilegibles", ilegibles.to_string()));
    }
    Ok(r)
}

fn texto(h: R<HSTRING>) -> Option<String> {
    h.ok().map(|h| h.to_string_lossy()).filter(|s| !s.trim().is_empty())
}

/// `None` si el paquete instalado no está en el catálogo.
fn candidato(p: &wg::CatalogPackage) -> R<Option<Candidato>> {
    if p.AvailableVersions()?.Size()? == 0 {
        return Ok(None);
    }
    let inst = p.InstalledVersion()?;
    let nueva = p.DefaultInstallVersion()?;
    let ofrecida = p.IsUpdateAvailable()?;
    let mut detalle = Detalle::default();
    let mut fabricante = texto(inst.Publisher());
    if ofrecida {
        if let Ok(m) = nueva.GetCatalogPackageMetadata() {
            detalle.novedades_url = texto(m.ReleaseNotesUrl()).filter(|u| crate::abrir::enlace_valido(u));
            detalle.descripcion = texto(m.ShortDescription());
            fabricante = texto(m.Publisher()).or(fabricante);
        }
        detalle.metodo = texto(inst.GetMetadata(wg::PackageVersionMetadataField::InstallerType));
        // WinGet solo ofrece versiones con instalador aplicable a este equipo.
        detalle.compatible = Some(true);
    }
    Ok(Some(Candidato {
        id: p.Id()?.to_string_lossy(),
        nombre: p.Name()?.to_string_lossy(),
        fabricante,
        clave_instalado: None,
        codigos: inst.ProductCodes().map(|v| v.into_iter().map(|h| h.to_string_lossy()).collect()).unwrap_or_default(),
        familias: inst.PackageFamilyNames().map(|v| v.into_iter().map(|h| h.to_string_lossy()).collect()).unwrap_or_default(),
        version_instalada: texto(inst.Version()),
        version_disponible: texto(nueva.Version()),
        ofrecida,
        decide_el_proveedor: false,
        tipo: Tipo::Programa,
        // WinGet no dice si es de seguridad.
        categoria: Categoria::Recomendada,
        salto_de_rama: false,
        accion: Accion::Actualizar,
        ancla: None,
        avisos: vec![],
        detalle,
    }))
}

/// Versión que WinGet ve instalada ahora mismo de ese paquete. Solo consulta.
pub fn version_instalada(clases: &Clases, id: &str, codigo: Option<&str>) -> R<Option<String>> {
    let combinado = conectar(clases, wg::CompositeSearchBehavior::RemotePackagesFromAllCatalogs)?;
    let mirar = |codigo: Option<&str>| -> R<Option<String>> {
        let opciones: wg::FindPackagesOptions = crear(&clases.buscar)?;
        opciones.Filters()?.Append(&filtro(clases, wg::PackageMatchField::Id, id)?)?;
        if let Some(c) = codigo {
            opciones.Filters()?.Append(&filtro(clases, wg::PackageMatchField::ProductCode, c)?)?;
        }
        let lista = buscar(&combinado, &opciones)?;
        if lista.Size()? != 1 {
            return Ok(None);
        }
        Ok(lista.GetAt(0)?.CatalogPackage()?.InstalledVersion().ok().and_then(|v| texto(v.Version())))
    };
    match mirar(None)? {
        Some(v) => Ok(Some(v)),
        None if codigo.is_some() => mirar(codigo),
        None => Ok(None),
    }
}

/// Última versión en el catálogo de cada identificador, esté o no instalado. Solo consulta.
pub fn versiones_del_catalogo(clases: &Clases, ids: &[&str]) -> R<Vec<(String, String)>> {
    let _com = Com::iniciar();
    let mut v = vec![];
    // Sin ningún identificador, la pregunta sería el catálogo entero.
    if ids.is_empty() {
        return Ok(v);
    }
    let gestor: wg::PackageManager = crear(&clases.gestor)?;
    let catalogo = abrir(&catalogo_oficial(&gestor)?)?;
    let opciones: wg::FindPackagesOptions = crear(&clases.buscar)?;
    let selectores = opciones.Selectors()?;
    for id in ids {
        selectores.Append(&filtro(clases, wg::PackageMatchField::Id, id)?)?;
    }
    let lista = buscar(&catalogo, &opciones)?;
    for n in 0..lista.Size()? {
        let p = lista.GetAt(n)?.CatalogPackage()?;
        // Uno raro se queda sin versión, y por tanto dudoso, sin estropear los demás.
        if let Some(version) = p.DefaultInstallVersion().ok().and_then(|x| texto(x.Version())) {
            v.push((p.Id()?.to_string_lossy(), version));
        }
    }
    Ok(v)
}

// ---------- Segunda consulta ----------
//
// Al listar todo lo instalado, WinGet no enlaza un programa si varios paquetes del catálogo declaran
// su mismo código: Brave, Brave Beta y Brave Nightly, por ejemplo. Si se filtra por ese código enlaza
// el primero, aunque sea otro producto. Aquí se piden todos los que lo comparten y se elige con cuidado.

/// Pasado este tiempo no se empieza otra comprobación: lo ya encontrado no debe perderse por esto.
const PRESUPUESTO: Duration = Duration::from_secs(10);

/// Programas visibles que la primera consulta no ha relacionado con nada.
pub fn sin_enlazar<'a>(propios: &[&'a Instalado], inventario: &[Instalado], candidatos: &[Candidato]) -> Vec<&'a Instalado> {
    let enlazados: std::collections::HashSet<&str> =
        candidatos.iter().filter_map(|c| crate::identidad::buscar(c, inventario)).map(|(i, _)| i.clave.as_str()).collect();
    propios.iter().copied().filter(|i| !enlazados.contains(i.clave.as_str())).collect()
}

fn codigo(i: &Instalado) -> Option<&String> {
    i.codigo.as_ref().or(i.familia.as_ref())
}

/// Paquete del catálogo que declara el código de algún programa pendiente.
#[derive(Debug, Clone)]
pub struct Parecido {
    pub id: String,
    pub nombre: String,
}

fn filtro(clases: &Clases, campo: wg::PackageMatchField, valor: &str) -> R<wg::PackageMatchFilter> {
    let f: wg::PackageMatchFilter = crear(&clases.filtro)?;
    f.SetField(campo)?;
    f.SetOption(wg::PackageFieldMatchOption::EqualsCaseInsensitive)?;
    f.SetValue(&HSTRING::from(valor))?;
    Ok(f)
}

fn por_codigo(clases: &Clases, i: &Instalado) -> R<wg::PackageMatchFilter> {
    let campo = if i.codigo.is_some() { wg::PackageMatchField::ProductCode } else { wg::PackageMatchField::PackageFamilyName };
    filtro(clases, campo, codigo(i).map(String::as_str).unwrap_or_default())
}

/// Todos los códigos en una sola pregunta al catálogo. Devuelve también la conexión para confirmar.
fn buscar_parecidos(clases: &Clases, propios: &[&Instalado], cancelar: &Cancelacion) -> R<(wg::PackageCatalog, Vec<Parecido>)> {
    let gestor: wg::PackageManager = crear(&clases.gestor)?;
    let catalogo = abrir(&catalogo_oficial(&gestor)?)?;
    let opciones: wg::FindPackagesOptions = crear(&clases.buscar)?;
    let selectores = opciones.Selectors()?;
    for i in propios {
        selectores.Append(&por_codigo(clases, i)?)?;
    }
    if cancelar.cancelado() {
        return Err(windows::Win32::Foundation::E_ABORT.into());
    }
    let mut parecidos = vec![];
    // Sin ningún código, la pregunta sería el catálogo entero.
    if !propios.is_empty() {
        let lista = buscar(&catalogo, &opciones)?;
        for n in 0..lista.Size()? {
            let p = lista.GetAt(n)?.CatalogPackage()?;
            parecidos.push(Parecido { id: p.Id()?.to_string_lossy(), nombre: p.Name()?.to_string_lossy() });
        }
    }
    Ok((conectar(clases, wg::CompositeSearchBehavior::RemotePackagesFromAllCatalogs)?, parecidos))
}

/// Pregunta a WinGet si enlaza un paquete concreto con una instalación concreta.
fn confirmador<'a>(clases: &'a Clases, combinado: &'a wg::PackageCatalog, cancelar: &'a Cancelacion) -> impl FnMut(&Instalado, &str) -> R<Option<Candidato>> + 'a {
    let limite = std::time::Instant::now() + PRESUPUESTO;
    move |i, id| {
        if cancelar.cancelado() {
            return Err(windows::Win32::Foundation::E_ABORT.into());
        }
        if std::time::Instant::now() > limite {
            return Err(windows::Win32::Foundation::ERROR_TIMEOUT.to_hresult().into());
        }
        // Identificador y código a la vez: WinGet solo puede enlazar este paquete.
        let opciones: wg::FindPackagesOptions = crear(&clases.buscar)?;
        opciones.Filters()?.Append(&filtro(clases, wg::PackageMatchField::Id, id)?)?;
        opciones.Filters()?.Append(&por_codigo(clases, i)?)?;
        let lista = buscar(combinado, &opciones)?;
        if lista.Size()? != 1 {
            return Ok(None);
        }
        let p = lista.GetAt(0)?.CatalogPackage()?;
        // Sin versión instalada, WinGet no lo ha enlazado con nada.
        if p.InstalledVersion().is_err() {
            return Ok(None);
        }
        candidato(&p)
    }
}

/// Acepta un paquete solo si es el único que declara el código, se llama igual y WinGet lo enlaza
/// precisamente con esa instalación. En cualquier otro caso el programa se queda sin fuente.
/// Un error deja sin enlazar solo ese programa y se devuelve aparte.
pub fn elegir<E>(pendientes: &[&Instalado], parecidos: &[Parecido], mut confirmar: impl FnMut(&Instalado, &str) -> Result<Option<Candidato>, E>) -> (Vec<Candidato>, Option<E>) {
    let (mut v, mut error) = (vec![], None);
    'programa: for i in pendientes {
        let mut confirmados = vec![];
        for p in parecidos.iter().filter(|p| mismo_producto(&i.nombre, p)) {
            let c = match confirmar(i, &p.id) {
                Ok(Some(c)) => c,
                Ok(None) => continue,
                Err(e) => {
                    error = Some(e);
                    continue 'programa;
                }
            };
            let suyo = codigo(i).is_some_and(|x| c.codigos.iter().chain(&c.familias).any(|y| y.eq_ignore_ascii_case(x)));
            if suyo {
                confirmados.push(c);
            }
        }
        if let [_] = confirmados[..] {
            let c = confirmados.remove(0);
            v.push(Candidato { clave_instalado: Some(i.clave.clone()), ..c });
        }
    }
    (v, error)
}

/// Mismo nombre y ninguna señal de que sea otro canal, otra edición u otra arquitectura.
pub fn mismo_producto(instalado: &str, p: &Parecido) -> bool {
    use crate::identidad::normalizar;
    const ARQUITECTURA: [&str; 3] = ["x64", "x86", "arm64"];
    const CANAL: [&str; 10] = ["alpha", "beta", "canary", "dev", "insider", "insiders", "nightly", "preview", "rc", "arm64"];
    if normalizar(instalado).is_empty() || normalizar(instalado) != normalizar(&p.nombre) {
        return false;
    }
    let palabras = |t: &str| -> Vec<String> { t.to_lowercase().split(|c: char| c.is_whitespace() || "()[],".contains(c)).filter(|x| !x.is_empty()).map(|x| match x { "64-bit" => "x64", "32-bit" => "x86", _ => x }.to_string()).collect() };
    let del_instalado = palabras(instalado);
    let dice = |x: &str| del_instalado.iter().any(|y| y == x);
    // `normalizar` quita los paréntesis, y ahí suele ir lo que distingue: «(libtorrent 2)», «(arm64)».
    let aclaraciones: String = p.nombre.split(['(', '[']).skip(1).filter_map(|t| t.split([')', ']']).next()).collect::<Vec<_>>().join(" ");
    let instalado_con_arquitectura = ARQUITECTURA.iter().any(|a| dice(a));
    let aclaraciones_bien = palabras(&aclaraciones).iter().all(|a| {
        let neutra = matches!(a.as_str(), "exe" | "msi") || (!instalado_con_arquitectura && matches!(a.as_str(), "x64" | "x86"));
        neutra || dice(a)
    });
    // El canal puede ir solo en el identificador. El primer tramo es el fabricante.
    let canal_bien = p.id.to_lowercase().split('.').skip(1).flat_map(|t| t.split('-')).all(|t| !CANAL.contains(&t) || dice(t));
    aclaraciones_bien && canal_bien
}

// ---------- Unidos a mano ----------

/// Paquetes del catálogo cuyo nombre o identificador contiene el texto. Solo consulta.
pub fn buscar_por_nombre(clases: &Clases, texto: &str) -> R<Vec<(String, String)>> {
    let _com = Com::iniciar();
    let texto = texto.trim();
    if texto.is_empty() {
        return Ok(vec![]);
    }
    let gestor: wg::PackageManager = crear(&clases.gestor)?;
    let catalogo = abrir(&catalogo_oficial(&gestor)?)?;
    let opciones: wg::FindPackagesOptions = crear(&clases.buscar)?;
    for campo in [wg::PackageMatchField::Name, wg::PackageMatchField::Id, wg::PackageMatchField::Moniker] {
        let f: wg::PackageMatchFilter = crear(&clases.filtro)?;
        f.SetField(campo)?;
        f.SetOption(wg::PackageFieldMatchOption::ContainsCaseInsensitive)?;
        f.SetValue(&HSTRING::from(texto))?;
        opciones.Selectors()?.Append(&f)?;
    }
    opciones.SetResultLimit(12)?;
    let lista = buscar(&catalogo, &opciones)?;
    let mut v = vec![];
    for n in 0..lista.Size()? {
        let p = lista.GetAt(n)?.CatalogPackage()?;
        v.push((p.Id()?.to_string_lossy(), p.Name()?.to_string_lossy()));
    }
    Ok(v)
}

/// Lo unido a mano por el usuario. Si WinGet reconoce esa instalación como de ese paquete, se actualiza
/// como cualquier otro; si no, solo se avisa: instalarlo encima podría dejar otra copia.
fn a_mano(clases: &Clases, enlaces: &[crate::politicas::Enlace], inventario: &[Instalado], ya: &[Candidato]) -> R<Vec<Candidato>> {
    let enlazados: std::collections::HashSet<&str> = ya.iter().filter_map(|c| crate::identidad::buscar(c, inventario)).map(|(i, _)| i.clave.as_str()).collect();
    let pendientes: Vec<_> = enlaces.iter().filter(|e| !e.winget.is_empty()).filter_map(|e| inventario.iter().find(|i| i.clave == e.clave && !enlazados.contains(i.clave.as_str())).map(|i| (e, i))).collect();
    if pendientes.is_empty() {
        return Ok(vec![]);
    }
    let combinado = conectar(clases, wg::CompositeSearchBehavior::RemotePackagesFromAllCatalogs)?;
    let (mut v, mut avisar) = (vec![], vec![]);
    for (e, i) in pendientes {
        if codigo(i).is_some() {
            let opciones: wg::FindPackagesOptions = crear(&clases.buscar)?;
            opciones.Filters()?.Append(&filtro(clases, wg::PackageMatchField::Id, &e.winget)?)?;
            opciones.Filters()?.Append(&por_codigo(clases, i)?)?;
            let lista = buscar(&combinado, &opciones)?;
            if lista.Size()? == 1 {
                let p = lista.GetAt(0)?.CatalogPackage()?;
                if p.InstalledVersion().is_ok() {
                    if let Some(c) = candidato(&p)? {
                        v.push(Candidato { clave_instalado: Some(i.clave.clone()), ..c });
                        continue;
                    }
                }
            }
        }
        avisar.push((e, i));
    }
    let ultimas = versiones_del_catalogo(clases, &avisar.iter().map(|(e, _)| e.winget.as_str()).collect::<Vec<_>>())?;
    for (e, i) in avisar {
        let ultima = ultimas.iter().find(|(id, _)| id.eq_ignore_ascii_case(&e.winget)).map(|(_, v)| v.clone());
        v.push(solo_avisar(e, i, ultima));
    }
    Ok(v)
}

pub fn solo_avisar(e: &crate::politicas::Enlace, i: &Instalado, ultima: Option<String>) -> Candidato {
    Candidato {
        id: e.winget.clone(),
        nombre: i.nombre.clone(),
        fabricante: i.fabricante.clone(),
        clave_instalado: Some(i.clave.clone()),
        codigos: vec![],
        familias: vec![],
        version_instalada: i.version.clone(),
        version_disponible: ultima.clone(),
        ofrecida: crate::version::la_ofrece(i.version.as_deref(), ultima.as_deref()),
        decide_el_proveedor: false,
        tipo: Tipo::Programa,
        categoria: Categoria::Manual,
        salto_de_rama: false,
        accion: Accion::Ninguna,
        ancla: None,
        avisos: vec![Aviso::new("enlace_solo_aviso")],
        detalle: Detalle { metodo: Some("a_mano".into()), ..Default::default() },
    }
}

// ---------- winget pin ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub id: String,
    pub ancla: Ancla,
}

fn ruta_pins() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
        .join(r"Packages\Microsoft.DesktopAppInstaller_8wekyb3d8bbwe\LocalState\pinning.db")
}

/// La API COM no expone los `pin`. WinGet los guarda en una base SQLite cuyo esquema es público en su
/// código fuente; se abre en modo de solo lectura. Sin archivo no hay ningún pin.
pub fn leer_pins(ruta: &Path) -> rusqlite::Result<Vec<Pin>> {
    if !ruta.exists() {
        return Ok(vec![]);
    }
    let c = rusqlite::Connection::open_with_flags(ruta, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(Duration::from_secs(2))?;
    let mut s = c.prepare("SELECT package_id, type, version FROM pin")?;
    let filas = s.query_map([], |f| {
        let (id, tipo, version): (String, i64, String) = (f.get(0)?, f.get(1)?, f.get(2)?);
        let ancla = match tipo {
            1 | 2 => Ancla::Suave,
            3 => Ancla::Rango(version),
            // Un tipo nuevo se trata como el más estricto.
            _ => Ancla::Bloqueada,
        };
        Ok(Pin { id, ancla })
    })?;
    filas.collect()
}

pub fn aplicar_pins(candidatos: &mut [Candidato], pins: &[Pin]) {
    let dureza = |a: &Ancla| match a {
        Ancla::Suave => 0,
        Ancla::Rango(_) => 1,
        Ancla::Bloqueada => 2,
    };
    for c in candidatos {
        // El pin puede ir por identificador del catálogo o por código o familia de lo instalado.
        c.ancla = pins
            .iter()
            .filter(|p| std::iter::once(&c.id).chain(&c.codigos).chain(&c.familias).any(|x| x.eq_ignore_ascii_case(&p.id)))
            .map(|p| p.ancla.clone())
            .max_by_key(dureza);
    }
}
