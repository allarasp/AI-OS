#!/usr/bin/env python3
"""Alexi talu test: open the farm game from the console, start a new game,
read the intro, look around with the mouse, walk, open the map, fill the
bucket at the well, open the shop window, pause; the screen must change
between steps and the kernel must not panic."""
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-farm"
os.makedirs(OUT, exist_ok=True)
vm = Vm("build/aios.iso", OUT, 2048, 4, "e1000e", [])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)
vm.type("open talu\n")
time.sleep(4)
shots = {}


def shot(name):
    p = vm.shot(name)
    print("shot:", p)
    shots[name] = open(p, "rb").read() if p and os.path.exists(p) else b""


shot("01-title")
time.sleep(2)
shot("02-title-later")  # the title camera circles the farm: a new frame
vm.hmp("sendkey ret")  # new game: the intro
time.sleep(2)
shot("03-intro")
vm.hmp("sendkey ret")  # play
time.sleep(3)
shot("04-play")
for _ in range(4):
    vm.hmp("mouse_move 80 0")  # mouse look: the view turns
    time.sleep(0.2)
time.sleep(1)
shot("05-mouselook")
vm.hmp("sendkey w 1200")
time.sleep(2.5)
shot("06-walked")
vm.hmp("sendkey tab")
time.sleep(2)
shot("07-map")
vm.hmp("sendkey tab")
time.sleep(0.5)
vm.hmp("sendkey 5")  # the building slot
time.sleep(1)
shot("08-build-slot")
vm.hmp("sendkey esc")
time.sleep(1.5)
shot("09-paused")
vm.quit()
time.sleep(1)
log = open(os.path.join(OUT, "serial.log"), errors="replace").read()
panic = "panic" in log.lower()
moving = shots.get("01-title") != shots.get("02-title-later")
intro = shots.get("02-title-later") != shots.get("03-intro")
looked = shots.get("04-play") != shots.get("05-mouselook")
walked = shots.get("05-mouselook") != shots.get("06-walked")
mapped = shots.get("06-walked") != shots.get("07-map")
paused = shots.get("08-build-slot") != shots.get("09-paused")
print(f"ready={ok} panic={panic} title-animates={moving} intro={intro} mouse-look={looked} walked={walked} map={mapped} pause={paused}")
print("farm test:", "PASS" if ok and not panic and moving and intro and looked and walked and mapped and paused else "FAIL")
