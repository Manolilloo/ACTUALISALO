"""Saca de recursos/logo/salo.svg el PNG, el .ico y el .res que llevan los programas. Necesita Chrome y Pillow.
Uso: python herramientas/logo.py"""
import pathlib, re, struct, subprocess, tempfile
from PIL import Image

RAIZ = pathlib.Path(__file__).resolve().parent.parent / "recursos" / "logo"
CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"
TAMANOS = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def dibujar(svg, lado, carpeta):
    html, png = carpeta / "x.html", carpeta / "x.png"
    html.write_text(f"<style>*{{margin:0}}svg{{display:block;width:{lado}px;height:{lado}px}}</style>{svg}", "utf8")
    subprocess.run([CHROME, "--headless", "--disable-gpu", f"--user-data-dir={carpeta / 'perfil'}", "--hide-scrollbars", "--default-background-color=00000000",
                    f"--window-size={lado},{lado}", f"--screenshot={png}", html.as_uri()], check=True, capture_output=True, timeout=60)
    return Image.open(png).convert("RGBA").copy()


def recurso(tipo, nombre, datos, opciones=0x1030):
    cabeza = struct.pack("<HHHH", 0xFFFF, tipo, 0xFFFF, nombre) + struct.pack("<IHHII", 0, opciones, 0, 0, 0)
    return struct.pack("<II", len(datos), len(cabeza) + 8) + cabeza + datos + b"\0" * (-len(datos) % 4)


# Sin el aire de los lados: en la barra de tareas se tiene que ver grande.
svg = (RAIZ / "salo.svg").read_text("utf8").replace('viewBox="0 0 256 256"', 'viewBox="20 25 216 216"')
# Por debajo de 24 px, sin mejillas ni brillo en los ojos, y con el contorno más gordo.
chico = re.sub(r'<ellipse[^>]*#ff7ac4[^>]*/>|<circle[^>]*r="4"[^>]*/>', "", svg).replace('stroke-width="8"', 'stroke-width="12"').replace('r="11"', 'r="14"')
with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
    grande, mini = (dibujar(x, 1024, pathlib.Path(t)) for x in (svg, chico))
grande.resize((512, 512), Image.LANCZOS).save(RAIZ / "salo.png", optimize=True)
imagenes = [(mini if n < 24 else grande).resize((n, n), Image.LANCZOS) for n in TAMANOS]
imagenes[-1].save(RAIZ / "actualisalo.ico", sizes=[(n, n) for n in TAMANOS], append_images=imagenes[:-1])

ico = (RAIZ / "actualisalo.ico").read_bytes()
n = struct.unpack_from("<H", ico, 4)[0]
res, grupo = recurso(0, 0, b"", 0), struct.pack("<HHH", 0, 1, n)
for i in range(n):
    e = struct.unpack_from("<BBBBHHII", ico, 6 + 16 * i)
    res += recurso(3, i + 1, ico[e[7]:e[7] + e[6]], 0x1010)
    grupo += struct.pack("<BBBBHHIH", *e[:7], i + 1)
(RAIZ / "actualisalo.res").write_bytes(res + recurso(14, 1, grupo))
print(n, "tamaños")
