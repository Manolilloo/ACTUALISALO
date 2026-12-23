"""Monta las imágenes del README en docs/imagenes, con las fotos de target/capturas-readme.
Antes: cargo test -p ventana --release -- --ignored capturas_del_readme
Uso: python herramientas/readme.py   (necesita Chrome y Pillow)"""
import pathlib, subprocess, tempfile
from PIL import Image

RAIZ = pathlib.Path(__file__).resolve().parent.parent
FOTOS, SALIDA = RAIZ / "target" / "capturas-readme", RAIZ / "docs" / "imagenes"
CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"
SALO = (RAIZ / "recursos/logo/salo.svg").read_text("utf8")
CLARO = dict(papel="#e4dbff", tinta="#1d0f5c", filo="#1d0f5c", suave="#5a4c94", tarjeta="#ffffff", luces=("#c9b8ff", "#ffc9e6", "#b9f7de"))
OSCURO = dict(papel="#110b2b", tinta="#f4f1ff", filo="#050210", suave="#bdb3e8", tarjeta="#221a52", luces=("#4327b8", "#6b1f57", "#0f5a47"))

BASE = """<!doctype html><meta charset=utf8><style>
*{margin:0;box-sizing:border-box}
body{font-family:'Segoe UI Variable Text','Segoe UI',sans-serif;width:%(ancho)dpx;height:%(alto)dpx;overflow:hidden;background:transparent}
.foto{display:block;border:3px solid %(filo)s;border-radius:18px}
h1{font-family:'Segoe UI Variable Display','Segoe UI',sans-serif;font-weight:800;letter-spacing:-2.5px;font-size:76px;line-height:1;color:%(tinta)s}
p{font-size:27px;line-height:1.35;color:%(suave)s;margin-top:18px}
.lona{position:relative;width:100%%;height:100%%;border-radius:32px;overflow:hidden;border:3px solid %(filo)s;background:
 radial-gradient(circle at 10%% 5%%,%(l0)s,transparent 45%%),radial-gradient(circle at 95%% 10%%,%(l1)s,transparent 45%%),radial-gradient(circle at 60%% 105%%,%(l2)s,transparent 50%%),%(papel)s}
.chapa{display:inline-block;margin:26px 10px 0 0;padding:9px 18px;border:2.5px solid %(filo)s;border-radius:15px;box-shadow:0 5px 0 %(filo)s;font-size:20px;font-weight:700;color:%(tinta)s;background:%(tarjeta)s}
.menta{background:#3ef0b0;color:#073d2b}
</style>"""


def pinta(cuerpo, colores, ancho, alto, destino, carpeta):
    c = dict(colores, ancho=ancho, alto=alto, **{f"l{i}": x for i, x in enumerate(colores["luces"])})
    html, png = carpeta / "x.html", carpeta / "x.png"
    html.write_text(BASE % c + cuerpo, "utf8")
    subprocess.run([CHROME, "--headless", "--disable-gpu", "--allow-file-access-from-files", f"--user-data-dir={carpeta / 'perfil'}", "--hide-scrollbars",
                    "--force-device-scale-factor=1.5", "--default-background-color=00000000", f"--window-size={ancho},{alto}", f"--screenshot={png}", html.as_uri()],
                   check=True, capture_output=True, timeout=60)
    im = Image.open(png).convert("RGBA")
    # 256 colores harían franjas en los degradados: WebP pesa menos y no las hace.
    im.save(SALIDA / f"{destino}.webp", quality=88, method=6)
    print(destino, im.size, (SALIDA / f"{destino}.webp").stat().st_size // 1024, "KB")


def foto(n):
    return (FOTOS / f"{n}.bmp").as_uri()


SALIDA.mkdir(parents=True, exist_ok=True)
with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
    t = pathlib.Path(t)
    for tema, col in (("claro", CLARO), ("oscuro", OSCURO)):
        salo = SALO.replace("<svg ", '<svg style="width:210px;height:210px;display:block;margin:0 0 18px -14px" ')
        pinta(f"""<div class=lona><div style="position:absolute;left:62px;top:88px;width:500px">{salo}<h1>ACTUALISALO</h1>
<p>Todas las actualizaciones de tu PC,<br>en una sola lista y con un clic.</p>
<span class="chapa menta">Windows 11</span><span class=chapa>Gratis</span><span class=chapa>Sin anuncios</span></div>
<img class=foto style="position:absolute;left:630px;top:70px;width:900px;box-shadow:0 10px 0 {col['filo']}" src="{foto('lista-' + tema)}"></div>""", col, 1280, 640, f"portada-{tema}", t)
        for n, alto in (("actualizando", 597), ("detalle", 543)):
            pinta(f'<img class=foto style="width:900px" src="{foto(n + "-" + tema)}">', col, 900, alto, f"{n}-{tema}", t)
    # La misma esquina de la ventana con cada color.
    trozos = "".join(f'<div style="border:3px solid #1d0f5c;border-radius:18px;background:url({foto(f)}) 0 0/860px auto"></div>'
                     for f in ("lista-claro", "color-chicle", "color-mar", "color-bosque"))
    pinta(f'<div style="display:grid;grid-template-columns:1fr 1fr;gap:14px;width:900px;height:597px">{trozos}</div>', CLARO, 900, 597, "colores", t)
