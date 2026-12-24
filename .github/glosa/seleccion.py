"""Opens Glosa on Windows and selects text in the pages and in the Spanish panel (with a stand-in
for Claude Code). Exits 1 when the app closes, or when nothing was selected."""
import ctypes, os, subprocess, sys, tempfile, time
from ctypes import wintypes

u = ctypes.windll.user32
k = ctypes.windll.kernel32
u.SetProcessDPIAware()
u.GetClipboardData.restype = ctypes.c_void_p
k.GlobalLock.restype = ctypes.c_void_p
k.GlobalLock.argtypes = [ctypes.c_void_p]
k.GlobalUnlock.argtypes = [ctypes.c_void_p]

exe, here = os.path.abspath(sys.argv[1]), os.path.dirname(os.path.abspath(__file__))
tmp = tempfile.mkdtemp()
with open(os.path.join(tmp, "fake.py"), "w", encoding="utf-8") as f:
    f.write(
        "import sys, json\n"
        "s = sys.stdin.buffer.read().decode('utf-8').split('BLOQUES:\\n')[-1]\n"
        "print(json.dumps({'is_error': False, 'result': s.replace(']]\\n', ']]\\nTraducci\\u00f3n (*term*) ')}))\n"
    )
with open(os.path.join(tmp, "claude.cmd"), "w") as f:
    f.write(f'@"{sys.executable}" "{tmp}\\fake.py"\n')
env = dict(os.environ, PATH=tmp + os.pathsep + os.environ["PATH"], LOCALAPPDATA=os.path.join(tmp, "l"), APPDATA=os.path.join(tmp, "r"))
p = subprocess.Popen([exe, os.path.join(here, "seleccion.pdf")], env=env)


def alive(what):
    code = p.poll()
    print(f"{what}: " + ("open" if code is None else f"CLOSED, exit code {code & 0xFFFFFFFF:#x}"), flush=True)
    if code is not None:
        sys.exit(1)


def window():
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(h, _):
        pid = wintypes.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(pid))
        if pid.value == p.pid and u.IsWindowVisible(h):
            r = wintypes.RECT()
            u.GetWindowRect(h, ctypes.byref(r))
            if r.right - r.left > 300:
                found.append(h)
        return True

    u.EnumWindows(each, 0)
    return found[0] if found else None


def keys(*codes):
    for c in codes:
        u.keybd_event(c, 0, 0, 0)
    for c in reversed(codes):
        u.keybd_event(c, 0, 2, 0)
    time.sleep(1)


def drag(x0, y0, x1, y1):
    u.SetCursorPos(x0, y0)
    time.sleep(0.3)
    u.mouse_event(2, 0, 0, 0, 0)
    for i in range(1, 13):
        u.SetCursorPos(x0 + (x1 - x0) * i // 12, y0 + (y1 - y0) * i // 12)
        time.sleep(0.08)
    u.mouse_event(4, 0, 0, 0, 0)
    time.sleep(2)


def clipboard():
    text = ""
    if u.OpenClipboard(None):
        h = u.GetClipboardData(13)
        if h:
            text = ctypes.wstring_at(k.GlobalLock(h))
            k.GlobalUnlock(h)
        u.EmptyClipboard()
        u.CloseClipboard()
    return text


for _ in range(60):
    alive("starting")
    h = window()
    if h:
        break
    time.sleep(1)
else:
    sys.exit("no window")
time.sleep(8)
u.ShowWindow(h, 3)
u.SetForegroundWindow(h)
time.sleep(4)
r = wintypes.RECT()
u.GetWindowRect(h, ctypes.byref(r))
w, t = r.right - r.left, r.bottom - r.top
print("window", w, t, flush=True)
at = lambda fx, fy: (r.left + int(w * fx), r.top + int(t * fy))
clipboard()

copied = {}
drag(*at(0.35, 0.55), *at(0.6, 0.75))
alive("selected in the pages")
keys(0x11, 0x43)
copied["pages"] = clipboard()
alive("copied")
keys(0x1B)
keys(0x11, 0x10, 0x59)
time.sleep(12)
alive("panel open")
drag(*at(0.68, 0.45), *at(0.9, 0.7))
alive("selected in the panel")
keys(0x11, 0x43)
copied["panel"] = clipboard()
alive("copied")
keys(0x1B)
for n in range(3):
    drag(*at(0.15, 0.5), *at(0.4, 0.75))
    drag(*at(0.68, 0.4), *at(0.9, 0.8))
alive("selected again")
time.sleep(5)
alive("the end")
p.kill()
for where, text in copied.items():
    print(f"{where}: {len(text)} characters copied: {text[:60]!r}")
if not all(copied.values()):
    sys.exit("nothing was selected somewhere: the test proves nothing")
