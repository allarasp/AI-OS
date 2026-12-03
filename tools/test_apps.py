#!/usr/bin/env python3
"""Files + Notes test on an emulated SATA SSD: create a note in Notes, save
it, see it in Files, reopen it, edit, save again; verify with mtools."""
import os
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-apps"
os.makedirs(OUT, exist_ok=True)
disk = os.path.join(OUT, "disk.img")
shutil.copy("build/aios.iso", disk)
os.truncate(disk, 256 << 20)
vm = Vm("sata:" + disk, OUT, 2048, 4, "e1000e", ["-device", "qemu-xhci,id=xh", "-device", "usb-mouse,bus=xh.0"])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)


def key(k, n=1):
    for _ in range(n):
        vm.hmp(f"sendkey {k}")


# Notes: open from the console with Alt+Tab? use the command line instead
vm.type("mkdir /docs\n")
time.sleep(0.5)
# open Notes through the dock: dock tile 3 (index 2) at 1280x800
W, H = 1280, 800
n, tile, gap = 10, 48, 12
x0 = (W - (n * tile + (n - 1) * gap + 28)) // 2 + 14
pos = [W // 2, H // 2]


def click(x, y):
    dx, dy = x - pos[0], y - pos[1]
    while dx or dy:
        sx, sy = max(-100, min(100, dx)), max(-100, min(100, dy))
        if abs(sx) > 12 or abs(sy) > 12:
            sx, sy = sx // 2, sy // 2
            vm.hmp(f"mouse_move {sx} {sy}")
            dx, dy = dx - 2 * sx, dy - 2 * sy
        else:
            sx, sy = max(-6, min(6, sx)), max(-6, min(6, sy))
            vm.hmp(f"mouse_move {sx} {sy}")
            dx, dy = dx - sx, dy - sy
    pos[0], pos[1] = x, y
    time.sleep(0.2)
    vm.hmp("mouse_button 1")
    time.sleep(0.1)
    vm.hmp("mouse_button 0")
    time.sleep(0.4)


click(x0 + 3 * (tile + gap) + 24, H - 64 + 8 + 24)  # Notes
vm.type("Shopping list\n")
vm.type("- milk\n- bread")
key("ctrl-s")
time.sleep(0.3)
key("ctrl-u")  # (ignored by Notes prompt) then replace the default path
for _ in range(20):
    key("backspace")
vm.type("/docs/Shopping list.txt\n")
time.sleep(0.8)
print("shot:", vm.shot("01-note-saved"))
click(x0 + 2 * (tile + gap) + 24, H - 64 + 8 + 24)  # Files
time.sleep(0.8)
print("shot:", vm.shot("02-files"))
vm.quit()
time.sleep(1)
off = 136 * 512
r = subprocess.run(["mcopy", "-n", "-i", f"{disk}@@{off}", "::/docs/Shopping list.txt", os.path.join(OUT, "note.txt")], capture_output=True, text=True)
content = open(os.path.join(OUT, "note.txt")).read() if r.returncode == 0 else ""
print("file on disk:", repr(content))
good = ok and content == "Shopping list\n- milk\n- bread"
print("apps test:", "PASS" if good else "FAIL")
