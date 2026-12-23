//! Tipos compartidos. Todo se puede guardar y sacar como JSON.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Mensaje sin redactar: un código y sus datos. El texto está en `textos/es.txt`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Aviso {
    pub codigo: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub datos: Vec<String>,
}

impl Aviso {
    pub fn new(codigo: &str) -> Self {
        Self { codigo: codigo.into(), datos: vec![] }
    }
    pub fn con(codigo: &str, dato: impl Into<String>) -> Self {
        Self { codigo: codigo.into(), datos: vec![dato.into()] }
    }
}

// ---------- Inventario ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origen {
    Registro,
    Appx,
    Herramienta,
    Driver,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Ambito {
    Equipo,
    Usuario,
}

/// Quién mantiene realmente la instalación.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Gestor {
    Instalador,
    Store,
    Steam,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum MotivoOculto {
    ComponenteSistema,
    ParteDeOtro,
    Parche,
    Framework,
    JuegoDeLauncher,
    SinNombre,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Instalado {
    /// Identificador local y estable: fuente más clave.
    pub clave: String,
    pub nombre: String,
    pub version: Option<String>,
    /// La versión se ha leído del ejecutable porque el registro no la traía.
    #[serde(default)]
    pub version_del_ejecutable: bool,
    pub fabricante: Option<String>,
    pub origen: Origen,
    pub ambito: Ambito,
    pub gestor: Gestor,
    /// Clave de desinstalación o código MSI, en minúsculas.
    pub codigo: Option<String>,
    /// Familia de paquete MSIX o, en un driver, el identificador de hardware. En minúsculas.
    pub familia: Option<String>,
    pub oculto: Option<MotivoOculto>,
    /// Otras entradas que describen el mismo producto.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duplicados: Vec<String>,
}

// ---------- Lo que responde un proveedor ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Tipo {
    Programa,
    Sistema,
    Driver,
    Firmware,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Destino {
    NvidiaApp,
    Store,
    WindowsUpdate,
    Icue,
    RazerSynapse,
    MsiCenter,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Accion {
    /// Hay mecanismo oficial y se puede marcar para actualizarla.
    Actualizar,
    AbrirApp(Destino),
    Ninguna,
}

/// Lo desconocido se queda en `None` y se muestra como «desconocido».
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Detalle {
    pub descripcion: Option<String>,
    pub fecha: Option<i64>,
    pub tamano: Option<u64>,
    /// El proveedor solo da un máximo, no el tamaño real de la descarga.
    #[serde(default)]
    pub tamano_es_maximo: bool,
    pub novedades_url: Option<String>,
    pub metodo: Option<String>,
    pub compatible: Option<bool>,
    pub requiere_admin: Option<bool>,
    pub requiere_reinicio: Option<bool>,
    pub requiere_cerrar: Option<bool>,
}

/// Versión fijada por el usuario en la herramienta del proveedor (`winget pin`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Ancla {
    /// Fuera de «actualizar todo», pero se puede actualizar a mano.
    Suave,
    /// Solo versiones dentro del patrón, por ejemplo `1.2.*`.
    Rango(String),
    Bloqueada,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Candidato {
    pub id: String,
    pub nombre: String,
    pub fabricante: Option<String>,
    /// Señales para encontrar la instalación, de más a menos fiables.
    #[serde(default)]
    pub clave_instalado: Option<String>,
    #[serde(default)]
    pub codigos: Vec<String>,
    #[serde(default)]
    pub familias: Vec<String>,
    pub version_instalada: Option<String>,
    pub version_disponible: Option<String>,
    /// El proveedor lo ofrece como actualización.
    pub ofrecida: bool,
    /// El proveedor decide por sí mismo si procede y no hay que comparar versiones.
    #[serde(default)]
    pub decide_el_proveedor: bool,
    pub tipo: Tipo,
    pub categoria: Categoria,
    #[serde(default)]
    pub salto_de_rama: bool,
    pub accion: Accion,
    #[serde(default)]
    pub ancla: Option<Ancla>,
    #[serde(default)]
    pub avisos: Vec<Aviso>,
    #[serde(default)]
    pub detalle: Detalle,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Respuesta {
    pub candidatos: Vec<Candidato>,
    /// Claves del inventario comprobadas sin novedad.
    #[serde(default)]
    pub comprobados: Vec<String>,
    #[serde(default)]
    pub avisos: Vec<Aviso>,
    /// Solo lo contesta el proveedor de Spicetify.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personalizacion: Option<Personalizacion>,
}

/// Qué le pasaría a un Spotify personalizado si se actualiza.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Personalizacion {
    /// No está personalizado: se actualiza como cualquier otra app.
    SinUsar,
    /// Compatible hasta esa versión. `antes`: fila que hay que actualizar primero.
    Hasta { version: String, antes: Option<String> },
    SinConfirmar(Aviso),
}

// ---------- Resultado ----------

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Categoria {
    SeguridadCritica,
    Importante,
    Recomendada,
    Opcional,
    Beta,
    Firmware,
    Manual,
    NoCompatible,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Estado {
    Actualizacion,
    SaltoDeRama,
    Dudoso,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Riesgo {
    Bajo,
    Medio,
    Alto,
}

/// Cómo se ha unido el candidato con la instalación.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Confianza {
    SoloNombre,
    NombreYFabricante,
    Catalogo,
    CodigoDeProducto,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Fila {
    /// `proveedor:id`. Es también la clave de las políticas del usuario.
    pub id: String,
    pub proveedor: String,
    pub nombre: String,
    pub instalada: Option<String>,
    pub disponible: Option<String>,
    pub tipo: Tipo,
    pub estado: Estado,
    pub categoria: Categoria,
    pub riesgo: Riesgo,
    pub confianza: Confianza,
    pub fabricante: Option<String>,
    pub clave_instalado: Option<String>,
    pub accion: Accion,
    /// «Actualizar todo» puede incluirla.
    pub marcable: bool,
    pub marcada: bool,
    /// Por qué está en ese estado o por qué se ha apartado.
    pub motivo: Option<Aviso>,
    /// Por qué la ha apartado el usuario con sus políticas.
    #[serde(default)]
    pub apartada_por_usuario: Option<Aviso>,
    /// Apartada por el motor, no por el usuario: no vuelve al cambiar las políticas.
    #[serde(default)]
    pub apartada_por_motor: bool,
    pub avisos: Vec<Aviso>,
    pub ancla: Option<Ancla>,
    pub detalle: Detalle,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case", tag = "estado")]
pub enum EstadoProveedor {
    Pendiente,
    Correcto { momento: i64, reutilizado: bool },
    /// No hace falta en este equipo, por ejemplo NVIDIA sin gráfica NVIDIA.
    NoAplica,
    Fallido { motivo: Aviso },
    TiempoAgotado,
    Cancelado,
    /// El usuario ha pedido buscar solo en otros.
    NoConsultado,
}

impl EstadoProveedor {
    pub fn es_fallo(&self) -> bool {
        matches!(self, Self::Fallido { .. } | Self::TiempoAgotado | Self::Cancelado)
    }
    /// Lo que le corresponde sigue sin mirarse.
    pub fn sin_respuesta(&self) -> bool {
        self.es_fallo() || matches!(self, Self::Pendiente | Self::NoConsultado)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct InformeProveedor {
    pub id: String,
    pub nombre: String,
    #[serde(flatten)]
    pub estado: EstadoProveedor,
    pub milisegundos: Option<u64>,
    /// App oficial donde mirarlo a mano si esta consulta falla.
    #[serde(default)]
    pub abre_app: Option<Destino>,
    #[serde(default)]
    pub avisos: Vec<Aviso>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Cobertura {
    pub comprobados: usize,
    pub sin_fuente: usize,
    pub dudosos: usize,
    /// Su proveedor ha fallado o aún no ha respondido.
    pub sin_comprobar: usize,
    pub drivers_comprobados: usize,
    pub drivers_sin_comprobar: usize,
    /// Nombres de los proveedores que han fallado.
    pub fallos: Vec<String>,
    /// Elementos visibles sin fuente, para consultarlos.
    pub lista_sin_fuente: Vec<String>,
    /// Sus claves, en el mismo orden: el usuario puede unirlos a mano con WinGet.
    #[serde(default)]
    pub claves_sin_fuente: Vec<String>,
    /// Y la versión que se tiene de cada uno, o vacía si Windows no la dice.
    #[serde(default)]
    pub versiones_sin_fuente: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ResumenInventario {
    pub total: usize,
    pub visibles: usize,
    pub drivers: usize,
    pub ocultos: BTreeMap<MotivoOculto, usize>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EstadoBusqueda {
    EnCurso,
    Completa,
    Cancelada,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Resultado {
    pub formato: u32,
    pub inicio: i64,
    pub fin: Option<i64>,
    pub estado: EstadoBusqueda,
    pub filas: Vec<Fila>,
    /// Novedades que no se proponen, cada una con su motivo. Nada se pierde en silencio.
    pub apartadas: Vec<Fila>,
    pub proveedores: Vec<InformeProveedor>,
    pub cobertura: Cobertura,
    pub inventario: ResumenInventario,
    #[serde(default)]
    pub avisos: Vec<Aviso>,
}

pub const FORMATO: u32 = 1;

impl Resultado {
    /// Solo es cierto si de verdad se ha podido comprobar todo.
    pub fn todo_al_dia(&self) -> bool {
        let c = &self.cobertura;
        self.estado == EstadoBusqueda::Completa
            && self.filas.is_empty()
            && self.apartadas.is_empty()
            && c.comprobados > 0
            && c.sin_fuente + c.dudosos + c.sin_comprobar + c.drivers_sin_comprobar == 0
            && c.fallos.is_empty()
            && self.avisos.is_empty()
    }
}
