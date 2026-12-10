"""Windows duman testi: sunucuyu başlatır, protokol üzerinden kare/dokunma/komut dener.

Kullanım: python smoke.py <pc-server-windows.exe>
"""
import ctypes
import ctypes.wintypes as wt
import json
import os
import re
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time

sys.stdout.reconfigure(encoding="utf-8")
exe = sys.argv[1]
sel = sys.argv[2] if len(sys.argv) > 2 else "0"
PORT = 5577
ctypes.windll.user32.SetProcessDPIAware()  # fiziksel piksel (sunucuyla aynı)

# Birincil monitörün konumu: sunucunun kendi listesinden.
out = subprocess.run([exe, "--list-monitors"], capture_output=True, text=True, encoding="utf-8", timeout=30).stdout
print(out)
m = re.search(r"0: (\d+)x(\d+) konum \((-?\d+), (-?\d+)\)", out)
assert m, "monitör listelenemedi"
mw, mh, mx, my = map(int, m.groups())
if sel != "0":
    # Sanal monitör ana ekranın yanında; konumu listeden, boyutu tablet boyutu (1024x480) olarak al.
    m2 = re.search(r"1: (\d+)x(\d+) konum \((-?\d+), (-?\d+)\)", out)
    assert m2, "sanal monitör listede yok"
    mx, my = int(m2.group(3)), int(m2.group(4))
    mw, mh = 1024, 480

proc = subprocess.Popen([exe, "--port", str(PORT), "--monitor", sel, "--size", "1024x480"])
failures = []


def check(name, ok, detail=""):
    print(("TAMAM  " if ok else "HATA   ") + name, detail)
    if not ok:
        failures.append(name)


try:
    sock = None
    for _ in range(40):
        try:
            sock = socket.create_connection(("127.0.0.1", PORT), timeout=5)
            break
        except OSError:
            time.sleep(0.5)
    assert sock, "sunucuya bağlanılamadı"

    state = {"frames": [], "cfg": None}
    lock = threading.Lock()
    buf = b""

    def read(n):
        global buf
        while len(buf) < n:
            d = sock.recv(65536)
            if not d:
                raise EOFError
            buf += d
        r, buf = buf[:n], buf[n:]
        return r

    def send(b):
        with lock:
            sock.sendall(b)

    def rx():
        try:
            while True:
                kind, n = struct.unpack(">BI", read(5))
                data = read(n)
                if kind == 1:
                    state["frames"].append(data)
                    send(bytes([3]))
                elif kind == 4:
                    state["cfg"] = json.loads(data)
        except Exception:
            pass

    threading.Thread(target=rx, daemon=True).start()

    # 1) kare + ayar
    for _ in range(100):
        if state["frames"] and state["cfg"]:
            break
        time.sleep(0.1)
    check("ayar alındı", state["cfg"] is not None and len(state["cfg"]["buttons"]) >= 1)
    check("kare alındı", len(state["frames"]) > 0)
    if state["frames"]:
        f = state["frames"][0]
        check("kare geçerli JPEG", f[:2] == b"\xff\xd8" and f[-2:] == b"\xff\xd9", f"{len(f)} bayt")
        # JPEG boyutu (SOF0/SOF2 işaretçisi)
        i = f.find(b"\xff\xc0")
        if i > 0:
            h, w = struct.unpack(">HH", f[i + 5 : i + 9])
            print(f"kare boyutu {w}x{h} (monitör {mw}x{mh})")
            if sel == "0":
                check("oran korunmuş", abs(w / h - mw / mh) < 0.02)
            else:
                check("sanal monitör tablet boyutunda", (w, h) == (1024, 480), f"{w}x{h}")

    # 2) dokunma: ekranın ortası, sonra sol-üst köşe
    pt = wt.POINT()
    for (fx, fy) in [(0.5, 0.5), (0.0, 0.0), (1.0, 1.0)]:
        x, y = int(fx * 65535), int(fy * 65535)
        send(struct.pack(">BBHH", 4, 0, x, y))
        time.sleep(0.1)
        send(struct.pack(">BBHH", 4, 2, x, y))
        time.sleep(0.2)
        ctypes.windll.user32.GetCursorPos(ctypes.byref(pt))
        ex = mx + fx * (mw - 1)
        ey = my + fy * (mh - 1)
        check(
            f"dokunma ({fx},{fy})",
            abs(pt.x - ex) <= 3 and abs(pt.y - ey) <= 3,
            f"imleç=({pt.x},{pt.y}) beklenen=({ex:.0f},{ey:.0f})",
        )

    # 3) komut tuşu
    marker = os.path.join(tempfile.gettempdir(), "tablet_smoke.txt")
    if os.path.exists(marker):
        os.remove(marker)
    cfg = state["cfg"]
    cfg["buttons"].append(
        {"id": 999, "label": "t", "color": "#000000", "type": "cmd", "value": f'echo merhaba> "{marker}"'}
    )
    raw = json.dumps(cfg).encode()
    send(struct.pack(">BI", 6, len(raw)) + raw)
    time.sleep(1)
    send(struct.pack(">BI", 5, 999))
    for _ in range(50):
        if os.path.exists(marker):
            break
        time.sleep(0.1)
    check("komut çalıştı", os.path.exists(marker))
finally:
    proc.kill()

if failures:
    print("BAŞARISIZ:", failures)
    sys.exit(1)
print("hepsi tamam")
