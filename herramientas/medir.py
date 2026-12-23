"""Mide los objetivos del proyecto con la versión final. Solo abre la ventana y busca: no instala nada.
Uso: medir.py <carpeta de datos temporal> [veces abrir] [veces buscar]. No uses el ratón encima mientras mide."""
import ctypes as C, ctypes.wintypes as W, os, statistics as st, subprocess, sys, time
R = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'target', 'release')
D, N, B = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 20, int(sys.argv[3]) if len(sys.argv) > 3 else 5
ENV = dict(os.environ, ACTUALISALO_DATOS=D)
k, u, g = C.WinDLL('kernel32'), C.WinDLL('user32'), C.WinDLL('gdi32')
u.SetProcessDpiAwarenessContext(C.c_void_p(-4))
u.GetDC.restype = W.HDC; u.GetDC.argtypes = [W.HWND]; u.ReleaseDC.argtypes = [W.HWND, W.HDC]; g.GetPixel.argtypes = [W.HDC, C.c_int, C.c_int]; g.GetPixel.restype = W.DWORD
u.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]; u.GetDpiForWindow.argtypes = [W.HWND]
k.K32GetProcessMemoryInfo.argtypes = [W.HANDLE, C.c_void_p, W.DWORD]; k.GetProcessTimes.argtypes = [W.HANDLE] + [C.c_void_p] * 4
class PMC(C.Structure): _fields_ = [('cb', W.DWORD), ('pf', W.DWORD)] + [(x, C.c_size_t) for x in 'pws ws qpp qp qnp qn pagefile ppagefile priv pws_priv commit'.split()]
def mem(h): p = PMC(); p.cb = C.sizeof(p); assert k.K32GetProcessMemoryInfo(h, C.byref(p), p.cb); return p
def cpu(h): a = [C.c_longlong() for _ in range(4)]; k.GetProcessTimes(h, *[C.byref(x) for x in a]); return (a[2].value + a[3].value) / 1e4
CB = C.WINFUNCTYPE(C.c_int, W.HWND, W.LPARAM)
def ventana(pid):
    o = []
    def f(h, _):
        q = W.DWORD(); u.GetWindowThreadProcessId(h, C.byref(q))
        r = W.RECT(); u.GetClientRect(h, C.byref(r))
        if q.value == pid and u.IsWindowVisible(h) and r.right > 300: o.append(h)
        return 1
    u.EnumWindows(CB(f), 0); return o[0] if o else None
def pintada(h):
    """La ficha azul de la primera sección del lateral ya está en la ventana."""
    e = u.GetDpiForWindow(h) / 96; dc = u.GetDC(h); c = g.GetPixel(dc, int(35 * e), int(100 * e)); u.ReleaseDC(h, dc)
    return c != 0xFFFFFFFF and (c >> 16) & 255 > (c & 255) + 60
def abrir():
    t = time.perf_counter(); p = subprocess.Popen([os.path.join(R, 'actualisalo.exe')], env=ENV); h = None
    while time.perf_counter() - t < 10:
        time.sleep(.002); h = ventana(p.pid)
        if h and pintada(h): return p, h, (time.perf_counter() - t) * 1e3
    c = None
    if h: e = u.GetDpiForWindow(h) / 96; dc = u.GetDC(h); c = g.GetPixel(dc, int(35 * e), int(100 * e)); u.ReleaseDC(h, dc)
    p.kill(); sys.exit(f'la ventana no se ha pintado (ventana {h}, color {c if c is None else hex(c)})')
def reposo(p, sufijo):
    time.sleep(2); h = int(p._handle); c = cpu(h); time.sleep(10)
    apunta('CPU en 10 s, ms' + sufijo, cpu(h) - c); apunta('RAM privada, MB' + sufijo, mem(h).pws_priv / 2**20)
M = {}
def apunta(n, x): M.setdefault(n, []).append(x)
subprocess.run([os.path.join(R, 'actualisalo-cli.exe'), 'buscar'], env=ENV, stdout=subprocess.DEVNULL)
for n in range(N + 2):
    p, h, ms = abrir()
    if n > 1: apunta('contenido visible, ms', ms)
    if 1 < n < 7: reposo(p, '')
    time.sleep(.7); p.kill(); p.wait(); time.sleep(.3)  # cerrada al instante, dejaría a medio abrir el proceso de los iconos
for n in range(B):
    # Datos nuevos cada vez, para que no reutilice la respuesta reciente.
    ENV['ACTUALISALO_DATOS'] = os.path.join(D, f'nueva{n}-{os.getpid()}')
    p, h, _ = abrir(); time.sleep(1); e = u.GetDpiForWindow(h) / 96
    # «Buscar», en el centro de la zona de la derecha.
    r = W.RECT(); u.GetClientRect(h, C.byref(r)); xy = int((r.right + 266 * e) / 2) | int(r.bottom / 2 + 105 * e) << 16
    for m, w in ((0x200, 0), (0x201, 1), (0x202, 0)): u.PostMessageW(h, m, w, xy); time.sleep(.05)
    u.PostMessageW(h, 0x2A3, 0, 0); pico = 0; fin = time.time() + 40
    while time.time() < fin: pico = max(pico, mem(int(p._handle)).ws); time.sleep(.02)
    apunta('residente buscando, MB', max(pico, mem(int(p._handle)).pws) / 2**20); apunta('CPU de la búsqueda, ms', cpu(int(p._handle)))
    reposo(p, ' tras buscar'); p.kill(); p.wait()
    time.sleep(1)
for n, x in M.items(): print(f'{n:32} n={len(x):<3} mediana={st.median(x):8.2f}  peor={max(x):8.2f}', [round(v, 1) for v in x] if len(x) < 8 else '')
t = [os.path.getsize(os.path.join(R, f)) for f in os.listdir(R) if f.startswith('actualisalo') and f.endswith('.exe') or f.endswith('.winmd')]
print(f'tamaño: {sum(t) / 1e6:.1f} MB en {len(t)} archivos')
