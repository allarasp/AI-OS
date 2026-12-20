#!/usr/bin/env python3
"""Alexi kalapüük test: open the fishing game from the console, start a new
game, walk, open the map, the fish book and the shop, jump to the reed bay
in the boat (test keys), cast, make a fish bite, reel it in and see the
catch card; the screen must change between steps and the kernel must not
panic."""
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

OUT = "build/test-fish"
os.makedirs(OUT, exist_ok=True)
vm = Vm("build/aios.iso", OUT, 2048, 4, "e1000e", [])
ok = vm.wait_for("AIOS-READY", 180) == "ok"
time.sleep(1.5)
vm.type("set fish_test=on\n")
time.sleep(1)
vm.type("open kala\n")
time.sleep(10)
shots = {}


def shot(name):
    p = vm.shot(name)
    print("shot:", p)
    shots[name] = open(p, "rb").read() if p and os.path.exists(p) else b""


shot("01-title")
time.sleep(2)
shot("02-title-later")  # the title camera swings over the lake
vm.hmp("sendkey ret")  # new game: the intro
time.sleep(2)
vm.hmp("sendkey ret")  # play
time.sleep(3)
shot("03-play")
vm.hmp("sendkey w 1000")
time.sleep(2.5)
shot("04-walked")
vm.hmp("sendkey m")
time.sleep(2.5)
shot("05-map")
vm.hmp("sendkey m")
time.sleep(1)
vm.hmp("sendkey k")
time.sleep(2.5)
shot("06-book")
vm.hmp("sendkey esc")
time.sleep(1)
vm.hmp("sendkey f10")  # the shop
time.sleep(2.5)
shot("07-shop")
vm.hmp("sendkey esc")
time.sleep(1)
for _ in range(3):  # home, the shop, the reed bay (in the boat)
    vm.hmp("sendkey f7")
    time.sleep(1)
time.sleep(1.5)
vm.hmp("sendkey f 700")  # cast
time.sleep(4)
vm.hmp("sendkey f9")  # a bite now
time.sleep(0.4)
vm.hmp("sendkey f")  # hook it
time.sleep(1)
for _ in range(14):  # reel in
    vm.hmp("sendkey f 900")
    time.sleep(1.6)
shot("08-catch")
vm.hmp("sendkey e")  # into the fish box
time.sleep(2)
shot("09-kept")
vm.hmp("sendkey esc")
time.sleep(1.5)
shot("10-paused")
vm.quit()
time.sleep(1)
log = open(os.path.join(OUT, "serial.log"), errors="replace").read()
panic = "panic" in log.lower()
moving = shots.get("01-title") != shots.get("02-title-later")
walked = shots.get("03-play") != shots.get("04-walked")
mapped = shots.get("04-walked") != shots.get("05-map")
book = shots.get("05-map") != shots.get("06-book")
shop = shots.get("06-book") != shots.get("07-shop")
caught = shots.get("08-catch") != shots.get("09-kept")
paused = shots.get("09-kept") != shots.get("10-paused")
print(f"ready={ok} panic={panic} title-animates={moving} walked={walked} map={mapped} book={book} shop={shop} catch={caught} pause={paused}")
print("fish test:", "PASS" if ok and not panic and moving and walked and mapped and book and shop and caught and paused else "FAIL")
