//! Las luces, pintadas una sola vez en imágenes pequeñas. Calcularlas punto a punto en cada imagen era
//! casi todo el trabajo de dibujar la ventana. Son tan suaves que no se nota que son pequeñas.

use slint::{Color, Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

/// Puntos de pantalla por cada punto del fondo, a lo ancho y a lo alto.
const GROSOR: f32 = 4.0;
const MANCHA: u32 = 230;

/// Una luz del fondo: centro (en partes del ancho y del alto), radio y color.
pub type Luz = (f32, f32, f32, Color);

/// Fondo de una ventana de `ancho` × `alto` puntos de pantalla. Los radios, en puntos de pantalla.
pub fn fondo(ancho: f32, alto: f32, base: Color, luces: [Luz; 3]) -> Image {
    let lado = |x: f32| (x / GROSOR).ceil().clamp(1.0, 4096.0) as u32;
    let (w, h) = (lado(ancho), lado(alto));
    let canales = |c: Color| [c.red(), c.green(), c.blue()].map(f32::from);
    let luces = luces.map(|(x, y, r, c)| (x * ancho / GROSOR, y * alto / GROSOR, GROSOR / r, canales(c)));
    let mut b = SharedPixelBuffer::<Rgb8Pixel>::new(w, h);
    for (fila, puntos) in b.make_mut_slice().chunks_mut(w as usize).enumerate() {
        for (i, p) in puntos.iter_mut().enumerate() {
            let mut c = canales(base);
            for (x, y, parte, luz) in &luces {
                let (dx, dy) = (i as f32 + 0.5 - x, fila as f32 + 0.5 - y);
                let fuerza = (1.0 - (dx * dx + dy * dy).sqrt() * parte).max(0.0);
                for (a, b) in c.iter_mut().zip(luz) {
                    *a += (b - *a) * fuerza;
                }
            }
            let [r, g, b] = c.map(|x| (x + 0.5) as u8);
            *p = Rgb8Pixel { r, g, b };
        }
    }
    Image::from_rgb8(b)
}

/// Una luz redonda que se apaga hacia el borde. El color se le pone al dibujarla.
pub fn mancha() -> Image {
    let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(MANCHA, MANCHA);
    let radio = MANCHA as f32 / 2.0;
    for (i, p) in b.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % MANCHA) as f32 + 0.5 - radio, (i as u32 / MANCHA) as f32 + 0.5 - radio);
        let a = (255.0 * (1.0 - (x * x + y * y).sqrt() / radio)).max(0.0) as u8;
        *p = Rgba8Pixel { r: 255, g: 255, b: 255, a };
    }
    Image::from_rgba8(b)
}
