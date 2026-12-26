<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/imagenes/portada-oscuro.webp">
    <img src="docs/imagenes/portada-claro.webp" alt="ACTUALISALO: todas las actualizaciones de tu PC, en una sola lista y con un clic" width="100%">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/Manolilloo/ACTUALISALO/releases/latest"><b>⬇️ Descargar</b></a> ·
  <a href="#cómo-se-usa">Cómo se usa</a> ·
  <a href="#qué-actualiza">Qué actualiza</a> ·
  <a href="#seguridad">Seguridad</a> ·
  <a href="docs/NOVEDADES.md">Novedades</a>
</p>

Windows Update por un lado, la Store por otro, y cada programa con su propio aviso. **ACTUALISALO lo junta todo en una lista**, te dice qué es seguro y lo actualiza cuando tú quieras. Y Salo, el bichito uva, te cuenta con la cara cómo va la cosa.

## Un clic y listo

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/imagenes/actualizando-oscuro.webp">
  <img src="docs/imagenes/actualizando-claro.webp" alt="Actualizando cinco programas: uno hecho, otro instalándose y tres en cola" width="100%">
</picture>

- Si no hay nada que decidir, **empieza al momento**. Windows te pide permiso una sola vez, si hace falta.
- ¿Tienes el programa abierto? Puede **pedirle que se cierre**. Nunca lo fuerza: si tienes algo sin guardar, no lo toca.
- Descarga varias cosas a la vez e instala de una en una.

## Sabes qué vas a instalar

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/imagenes/detalle-oscuro.webp">
  <img src="docs/imagenes/detalle-claro.webp" alt="Detalle de una actualización: versiones, riesgo, tamaño, fabricante y si hay que cerrar el programa" width="100%">
</picture>

- Cada actualización lleva su **riesgo**, su importancia y lo que se sabe de ella.
- Los **cambios grandes** van aparte y no se marcan solos.
- Puedes posponer, fijar una versión o excluir lo que no quieras tocar.
- Si algo no se ha podido comprobar, **te lo dice**. No te cuenta que todo está al día sin saberlo.

## A tu gusto

<img src="docs/imagenes/colores.webp" alt="La misma ventana en uva, chicle, mar y bosque" width="100%">

Tema claro u oscuro, cuatro colores, lista cómoda o compacta y animaciones a tu medida. Es ligera: unos 20 MB, sin nada funcionando de fondo ni al arrancar Windows.

## Qué actualiza

| | |
|---|---|
| 🪟 **Windows** | Windows Update y los drivers que ofrece |
| 📦 **Programas** | Todo lo que conoce WinGet |
| 🛍️ **Microsoft Store** | Las apps de la Store |
| 🐙 **GitHub** | Programas que unas tú con su proyecto |
| 🎧 **Casos especiales** | Spotify con Spicetify, Flutter y Logitech G HUB |
| 👉 **Te avisa o te abre su app** | NVIDIA, iCUE, Razer Synapse, MSI Center y algunos portables |

¿Falta algún programa? Únelo a mano desde «Ver qué se ha comprobado».

## Cómo se usa

1. Baja el `.zip` de la [última versión](https://github.com/Manolilloo/ACTUALISALO/releases/latest).
2. Descomprímelo en una carpeta tuya, por ejemplo en Documentos. En *Archivos de programa* no podría actualizarse sola.
3. Abre `actualisalo.exe` y pulsa **Buscar**. Buscar no cambia nada.
4. Deja marcado lo que quieras y pulsa **Actualizar**.

A partir de ahí **se actualiza sola**: baja la versión nueva y la pone al cerrarla. Se puede apagar en Ajustes.

> [!NOTE]
> La app no está firmada, porque un certificado cuesta dinero. La primera vez, Windows puede avisar de que no la conoce. Descárgala solo desde esta página.

Necesita Windows 11 de 64 bits (x64) y WinGet, que ya viene con él.

## Seguridad

- **Nunca** instala BIOS ni firmware, ni reinicia por su cuenta.
- Comprueba la **huella** de lo que baja ella misma y rechaza una firma manipulada.
- Antes de tocar Windows o los drivers, intenta crear un **punto de restauración**, y te avisa si no puede.
- Solo pide permisos de administrador para instalar, y con un programa aparte que solo sabe hacer eso.
- Sin cuentas, sin anuncios y sin recoger datos. Tu historial se queda en tu PC.

## Apoyar el proyecto

ACTUALISALO es gratis. Si te ahorra tiempo, puedes [invitarme a un café en Ko-fi](https://ko-fi.com/manolilloo). También está en la app, debajo de Ajustes: solo abre esa página en tu navegador.

## Para curiosos

<details>
<summary><b>Compilar y probar</b></summary>

Está hecha con [Rust](https://www.rust-lang.org/) y [Slint](https://slint.dev/).

```powershell
cargo build --workspace --release
cargo test --workspace
```

- Ventana: `target\release\actualisalo.exe`
- Línea de órdenes, con salida JSON: `target\release\actualisalo-cli.exe ayuda`

Necesitan al lado `Microsoft.Management.Deployment.winmd` y, para instalar, `actualisalo-auxiliar.exe`. La compilación ya los deja juntos.

Los datos se guardan en `%LOCALAPPDATA%\ACTUALISALO`. Para empezar de cero, borra esa carpeta. La variable `ACTUALISALO_DATOS` indica otra.

</details>

<details>
<summary><b>Qué hay en cada carpeta</b></summary>

| Carpeta | Contenido |
|---|---|
| `crates/nucleo` | Inventario, versiones, políticas y proveedores. En `actualizar`, el plan, el diario y la ejecución |
| `crates/instalar` | Comprobación de huella y firma, WinGet y protocolo con el auxiliar |
| `crates/auxiliar` | El proceso con permisos de administrador |
| `crates/ventana`, `crates/cli` | Ventana y línea de órdenes |
| `crates/winget-com` | API de WinGet, generada por `herramientas/generar-winget` |
| `herramientas` | Medidas, logo e imágenes de esta página |
| `docs` | Novedades de cada versión e imágenes |

</details>

<sub>Las capturas son de la app, con datos de ejemplo. Los nombres y logotipos de otros programas son de sus dueños; ACTUALISALO no tiene relación con ellos.</sub>
