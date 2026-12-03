#!/usr/bin/env python3
"""Paint test: draw a brush stroke, a rectangle and a fill with the mouse,
save as BMP on an emulated SATA disk, check the pixels with mtools."""
import os
import shutil
import struct
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-paint"
os.makedirs(OUT, exist_ok=True)
disk = os.path.join(OUT, "disk.img")
shutil.copy("build/aios.iso", disk)
os.truncate(disk, 256 << 20)
vm = Vm("sata:" + disk, OUT, 2048, 4, "e1000e", ["-device", "qemu-xhci,id=xh", "-device", "usb-mouse,bus=xh.0"])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)
W, H = 1280, 800
pos = [W // 2, H // 2]


def move(x, y):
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


def click(x, y):
    move(x, y)
    vm.hmp("mouse_button 1")
    vm.hmp("mouse_button 0")
    time.sleep(0.3)


def drag(path):
    move(*path[0])
    vm.hmp("mouse_button 1")
    for p in path[1:]:
        move(*p)
    vm.hmp("mouse_button 0")
    time.sleep(0.3)


n, tile, gap = 10, 48, 12
x0 = (W - (n * tile + (n - 1) * gap + 28)) // 2 + 14
click(x0 + 5 * (tile + gap) + 24, H - 64 + 8 + 24)  # Paint
time.sleep(0.8)
# Paint window: default rect (centred, 900 wide), client origin + toolbar 76 + 8
aw = W
wx = (aw - 900) // 2
wy = 40 + 12
cx, cy = wx + 1, wy + 30          # client origin
ix, iy = cx + 76 + 8, cy + 8       # image origin
drag([(ix + 40, iy + 40), (ix + 200, iy + 60), (ix + 300, iy + 160)])     # brush stroke (blue)
vm.type("r")                                                             # rectangle tool
drag([(ix + 350, iy + 50), (ix + 500, iy + 200)])
vm.type("f")                                                             # fill tool
# pick red from the palette (index 4: row 2, col 0); palette starts after tools+sizes
ty = 8 + 7 * 28 + 4 + 4 * 22 + 6
click(cx + 8 + 5, cy + ty + 2 * 22 + 5)
click(ix + 420, iy + 120)                                                # fill inside the rect
vm.hmp("sendkey ctrl-s")
time.sleep(0.3)
for _ in range(14):
    vm.hmp("sendkey backspace")
vm.type("/art.bmp\n")
time.sleep(1.0)
print("shot:", vm.shot("01-painted"))
vm.quit()
time.sleep(1)
off = 136 * 512
bmp = os.path.join(OUT, "art.bmp")
r = subprocess.run(["mcopy", "-n", "-i", f"{disk}@@{off}", "::/art.bmp", bmp], capture_output=True, text=True)
good = False
if r.returncode == 0:
    d = open(bmp, "rb").read()
    w, h = struct.unpack_from("<ii", d, 18)
    stride = (w * 3 + 3) // 4 * 4

    def px(x, y):
        o = 54 + (h - 1 - y) * stride + x * 3
        b, g, rr = d[o], d[o + 1], d[o + 2]
        return rr, g, b

    blue = px(40, 40)
    red = px(420, 120)
    white = px(600, 400) if w > 600 and h > 400 else px(w - 2, h - 2)
    print("size", w, h, "brush", blue, "fill", red, "background", white)
    good = blue == (0x1e, 0x88, 0xe5) and red == (0xe5, 0x39, 0x35) and white == (255, 255, 255)
print("paint test:", "PASS" if ok and good else "FAIL")
