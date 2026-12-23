//! Los iconos de los programas, ya listos para dibujar. Se leen en un hilo aparte: mientras llegan, o
//! si un programa no tiene, sale su inicial.

use super::*;
use nucleo::iconos::{leer, Icono};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Tamaños que se dibujan: en las listas y en el detalle. Slint no suaviza al agrandar ni al reducir, así
/// que cada uno se pide justo a su medida.
const LADOS: [f32; 2] = [32.0, 48.0];

#[derive(Default)]
pub struct Iconos {
    /// La de la pantalla. Cero hasta que se dibuja la ventana: antes no se sabe a qué tamaño leerlos.
    escala: f32,
    /// `None`: pedido y sin llegar, o no tiene.
    listos: HashMap<String, Option<[Image; 2]>>,
}

impl Iconos {
    pub fn chico(&self, clave: Option<String>) -> Image {
        self.uno(clave, 0)
    }

    pub fn grande(&self, clave: Option<String>) -> Image {
        self.uno(clave, 1)
    }

    fn uno(&self, clave: Option<String>, n: usize) -> Image {
        clave.and_then(|c| self.listos.get(&c)?.as_ref().map(|v| v[n].clone())).unwrap_or_default()
    }

    /// Un programa recién instalado o arreglado puede tener ahora el que antes le faltaba.
    pub fn olvidar_los_que_faltan(&mut self) {
        self.listos.retain(|_, v| v.is_some());
    }

    pub fn lados(escala: f32) -> [u32; 2] {
        LADOS.map(|l| (l * escala).round() as u32)
    }
}

impl App {
    /// Al abrir y al pasar a una pantalla con otra escala.
    pub fn cambiar_escala(&mut self, escala: f32) {
        self.iconos = Iconos { escala, ..Default::default() };
        self.repintar();
    }

    /// Pide los que aún no se han pedido. Cada uno, por su clave y su nombre.
    pub fn pedir_iconos(&mut self, de: impl IntoIterator<Item = (Option<String>, String)>) {
        let escala = self.iconos.escala;
        if escala == 0.0 {
            return;
        }
        let mut pedidos = vec![];
        for (clave, nombre) in de {
            let Some(clave) = clave.filter(|c| !self.iconos.listos.contains_key(c)) else { continue };
            self.iconos.listos.insert(clave.clone(), None);
            pedidos.push((clave, nombre));
        }
        if pedidos.is_empty() {
            return;
        }
        let _ = std::thread::Builder::new().name("iconos".into()).spawn(move || {
            let v = leer(&pedidos, &Iconos::lados(escala));
            let _ = slint::invoke_from_event_loop(move || con_app(|a| a.recibir_iconos(escala, v)));
        });
    }

    pub fn recibir_iconos(&mut self, escala: f32, v: Vec<(String, Vec<Icono>)>) {
        // Si entretanto ha cambiado la escala, ya no valen.
        if v.is_empty() || escala != self.iconos.escala {
            return;
        }
        for (clave, iconos) in v {
            let imagenes = iconos.iter().map(imagen).collect::<Vec<_>>().try_into().ok();
            self.iconos.listos.insert(clave, imagenes);
        }
        self.repintar();
        soltar_memoria();
    }

    /// Vuelve a pintar lo que se esté viendo.
    fn repintar(&mut self) {
        self.pintar();
        if self.lote.is_some() {
            self.pintar_lote();
        } else if self.ventana.upgrade().is_some_and(|v| v.get_vista() == 3) {
            self.ver_historial();
        }
    }
}

fn imagen(i: &Icono) -> Image {
    Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&i.pixeles, i.lado, i.lado))
}
