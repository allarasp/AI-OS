#!/usr/bin/env python3
"""Two Files windows and drag-and-drop: drag a file from one Files window
to another (a move), a file to the desktop (into /Desktop, shown as an
icon), and the desktop icon back into a window. Verified with mtools."""
import os
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-dnd"
os.makedirs(OUT, exist_ok=True)
disk = os.path.join(OUT, "disk.img")
shutil.copy("build/aios.iso", disk)
os.truncate(disk, 256 << 20)
vm = Vm("sata:" + disk, OUT, 2048, 4, "e1000e", ["-device", "qemu-xhci,id=xh", "-device", "usb-mouse,bus=xh.0"])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)
pos = [1280 // 2, 800 // 2]


def move(x, y):
    dx, dy = x - pos[0], y - pos[1]
    while dx or dy:
        # steps of at most 6 skip the pointer acceleration
        sx, sy = max(-6, min(6, dx)), max(-6, min(6, dy))
        vm.hmp(f"mouse_move {sx} {sy}")
        dx, dy = dx - sx, dy - sy
    pos[0], pos[1] = x, y
    time.sleep(0.2)


def click(x, y):
    move(x, y)
    vm.hmp("mouse_button 1")
    time.sleep(0.1)
    vm.hmp("mouse_button 0")
    time.sleep(0.5)


def drag(x0, y0, x1, y1):
    move(x0, y0)
    vm.hmp("mouse_button 1")
    time.sleep(0.2)
    move(x1, y1)
    time.sleep(0.3)
    vm.hmp("mouse_button 0")
    time.sleep(1.0)


def cmd(s):
    vm.type(s + "\n")
    time.sleep(0.6)


for c in ["mkdir /t1", "mkdir /t2", "write /t1/alpha.txt hello", "write /t1/beta.txt world"]:
    cmd(c)
click(1244, 65)  # close the system monitor: frees the right side of the desktop
cmd("open /t1")  # Files 1 at (310, 64)
click(100, 65)  # focus Juku again (its title bar, left of the Files window)
cmd("open /t2")  # Files 2 at (338, 92), cascaded
print("shot:", vm.shot("01-two-windows"))
# Files 1 is behind Juku: its title bar shows right of Juku; dragging it
# raises it and moves it to x = 16 (Files 2's right part stays visible)
drag(880, 75, 586, 75)
# Files 1 rows start at y = 64 + 30 + 96
drag(200, 201, 850, 420)  # alpha.txt -> Files 2 (/t2)
print("shot:", vm.shot("02-moved-to-t2"))
drag(200, 201, 1150, 620)  # beta.txt (now first in /t1) -> the desktop
print("shot:", vm.shot("03-on-desktop"))
drag(1224, 85, 850, 420)  # the desktop icon -> Files 2
print("shot:", vm.shot("04-back-in-t2"))
vm.quit()
time.sleep(1)
off = 136 * 512


def ls(p):
    r = subprocess.run(["mdir", "-b", "-i", f"{disk}@@{off}", "::" + p], capture_output=True, text=True)
    return sorted(os.path.basename(x.rstrip("/")) for x in r.stdout.split()) if r.returncode == 0 else None


t1, t2, dt = ls("/t1"), ls("/t2"), ls("/Desktop")
print("t1:", t1, "t2:", t2, "Desktop:", dt)
good = ok and t1 == [] and t2 == ["alpha.txt", "beta.txt"] and dt == []
print("drag and drop test:", "PASS" if good else "FAIL")
