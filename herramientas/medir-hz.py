"""hz.py <exe> <modo: full|raton|quieta> <pantalla 1|2> <carpeta datos> : abre la ventana, la pone en esa pantalla y mide."""
import ctypes as C, ctypes.wintypes as W, os, subprocess, sys, time, threading, math, re
u=C.WinDLL('user32'); k=C.WinDLL('kernel32'); u.SetProcessDpiAwarenessContext(C.c_void_p(-4))
u.PostMessageW.argtypes=[W.HWND,W.UINT,W.WPARAM,W.LPARAM]; u.SetWindowPos.argtypes=[W.HWND,W.HWND]+[C.c_int]*4+[W.UINT]
k.GetProcessTimes.argtypes=[W.HANDLE]+[C.c_void_p]*4
exe,modo,pant,datos=sys.argv[1],sys.argv[2],int(sys.argv[3]),sys.argv[4]
ancho,alto=(int(x) for x in (sys.argv[5] if len(sys.argv)>5 else '1180x780').split('x'))
class PMC(C.Structure): _fields_=[('cb',W.DWORD),('pf',W.DWORD)]+[(x,C.c_size_t) for x in 'pws ws a b c d e f priv pws_priv commit'.split()]
k.K32GetProcessMemoryInfo.argtypes=[W.HANDLE,C.c_void_p,W.DWORD]
def mem(h): p=PMC();p.cb=C.sizeof(p);k.K32GetProcessMemoryInfo(h,C.byref(p),p.cb);return p.pws_priv/2**20
def cpu(h): a=[C.c_longlong() for _ in range(4)];k.GetProcessTimes(h,*[C.byref(x) for x in a]);return (a[2].value+a[3].value)/1e7
env=dict(os.environ,ACTUALISALO_DATOS=datos)
if modo!='quieta': env['SLINT_DEBUG_PERFORMANCE']=('refresh_full_speed' if modo=='full' else 'refresh_lazy')+',console'
p=subprocess.Popen([exe],env=env,stderr=subprocess.PIPE,stdout=subprocess.DEVNULL,text=True,errors='replace')
lin=[]; threading.Thread(target=lambda:[lin.append((time.time(),l.strip())) for l in p.stderr],daemon=True).start()
h=None;CB=C.WINFUNCTYPE(C.c_int,W.HWND,W.LPARAM);t0=time.time()
def f(x,_):
    global h
    q=W.DWORD();u.GetWindowThreadProcessId(x,C.byref(q));r=W.RECT();u.GetClientRect(x,C.byref(r))
    if q.value==p.pid and u.IsWindowVisible(x) and r.right>300:h=x
    return 1
while not h and time.time()-t0<10: time.sleep(.01);u.EnumWindows(CB(f),0)
x,y=(300,200) if pant==1 else (600,-950)
u.SetWindowPos(h,None,x,y,ancho,alto,4|16); time.sleep(1.5)
ph=int(p._handle);c=cpu(ph);t=time.time();n=0
if modo=='raton':
    while time.time()-t<6:
        a=(time.time()-t)*2.2; X=int(ancho*(.6+.3*math.cos(a)));Y=int(alto*(.5+.35*math.sin(a)))
        u.PostMessageW(h,0x200,0,X|Y<<16);n+=1;time.sleep(.001)
else: time.sleep(10 if modo=='quieta' else 6)
d=time.time()-t
print(f'{modo} pantalla {pant} {ancho}x{alto}: cpu {100*(cpu(ph)-c)/d:.1f} % de un nucleo, RAM {mem(ph):.1f} MB, ratones {n/d:.0f}/s')
v=[float(m.group(1).replace(',','.')) for tt,l in lin if t+1<tt<t+d and (m:=re.search(r'([\d.]+)',l))]
print('  fps:',v[:8], lin[:2] if not v else '')
p.kill()
