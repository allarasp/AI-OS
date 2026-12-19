#!/usr/bin/env python3
"""Core Breach test: open the game from the console, start it, turn with
the mouse, walk, turn, fire and open the map; the screen must change between steps (the game
animates by itself) and the kernel must not panic."""
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-game"
os.makedirs(OUT, exist_ok=True)
vm = Vm("build/aios.iso", OUT, 2048, 4, "e1000e", [])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)
vm.type("open breach\n")
time.sleep(3)
shots = {}


def shot(name):
    p = vm.shot(name)
    print("shot:", p)
    shots[name] = open(p, "rb").read() if p and os.path.exists(p) else b""


shot("01-title")
time.sleep(2)
shot("02-title-later")  # the title camera turns: a new frame
vm.hmp("sendkey ret")
time.sleep(4)  # after the level message has faded: only turning changes the view
shot("03-level1")
for _ in range(4):
    vm.hmp("mouse_move 60 0")  # mouse look: the view turns
    time.sleep(0.2)
time.sleep(1)
shot("03b-mouselook")
vm.hmp("sendkey w 1500")
time.sleep(2.5)
shot("04-walked")
vm.hmp("sendkey right 600")
time.sleep(1.5)
vm.hmp("sendkey f")
time.sleep(0.15)
shot("05-fire")
time.sleep(1)
vm.hmp("sendkey tab")
time.sleep(1.5)
shot("06-map")
vm.hmp("sendkey tab")
vm.hmp("sendkey esc")
time.sleep(1.5)
shot("07-paused")
vm.quit()
time.sleep(1)
log = open(os.path.join(OUT, "serial.log"), errors="replace").read()
panic = "panic" in log.lower()
moving = shots.get("01-title") != shots.get("02-title-later")
walked = shots.get("03-level1") != shots.get("04-walked")
mapped = shots.get("05-fire") != shots.get("06-map")
looked = shots.get("03-level1") != shots.get("03b-mouselook")
print(f"ready={ok} panic={panic} title-animates={moving} mouse-look={looked} walked={walked} map={mapped}")
print("game test:", "PASS" if ok and not panic and moving and looked and walked and mapped else "FAIL")
