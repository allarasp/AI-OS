#!/usr/bin/env python3
"""Training package test: a tiny model and a small ZIP package (two
chapters of chat JSONL, an evaluation file, an audit folder that must be
skipped) on a second SATA disk. AI-OS imports the package, measures a
baseline, trains on the AI cores, saves its progress; the machine is then
switched off (no shutdown) and booted again, and the job must continue
from the saved step with the saved optimizer state."""
import io
import json
import os
import re
import shutil
import subprocess
import sys
import time
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from harness import Vm  # noqa: E402

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
os.chdir(ROOT)
OUT = "build/test-learnpkg"
os.makedirs(OUT, exist_ok=True)
ENGINE = "engine/target/release/aiengine"
subprocess.run(["cargo", "build", "--release", "--features", "std", "--manifest-path", "engine/Cargo.toml"], check=True, capture_output=True)
model = os.path.join(OUT, "tiny.gguf")
subprocess.run([ENGINE, "mktiny", "bytes", model, "--layers", "2", "--dim", "128"], check=True, capture_output=True)
# a second model (another name): switching keeps each model's progress
model2 = os.path.join(OUT, "tiny2.gguf")
subprocess.run([ENGINE, "mktiny", "bytes", model2, "--layers", "2", "--dim", "128", "--name", "AIOS tiny two", "--seed", "11"], check=True, capture_output=True)


def rec(q, a, ch, split, **kw):
    return json.dumps({"messages": [{"role": "user", "content": q}, {"role": "assistant", "content": a}], "chapter": ch, "split": split, **kw}) + "\n"


buf = io.BytesIO()
with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("pkg/chapters/01_Colours_train.jsonl", "".join(rec(f"colour {i}?", f"red {i}", 1, "train") for i in range(24)))
    z.writestr("pkg/chapters/02_Numbers_train.jsonl", "".join(rec(f"number {i}?", f"{i * 7}", 2, "train") for i in range(24)))
    z.writestr("pkg/chapters/01_Colours_eval.jsonl", "".join(rec(f"which colour {i}?", "red", 1, "eval", paired_case=i) for i in range(4)))
    z.writestr("pkg/audit/excluded.jsonl", rec("excluded?", "never trained", 1, "train"))
pkg = os.path.join(OUT, "pkg.zip")
open(pkg, "wb").write(buf.getvalue())

disk = os.path.join(OUT, "disk.img")
shutil.copy("build/aios.iso", disk)
os.truncate(disk, 256 << 20)
models = os.path.join(OUT, "models.img")
if os.path.exists(models):
    os.remove(models)
open(models, "wb").close()
os.truncate(models, 128 << 20)
subprocess.run(["mformat", "-F", "-v", "MODELS", "-i", models, "::"], check=True)
subprocess.run(["mmd", "-i", models, "::/aios", "::/aios/models", "::/aios/learn", "::/aios/other"], check=True)
subprocess.run(["mcopy", "-i", models, model2, "::/aios/other/tiny2.gguf"], check=True)
subprocess.run(["mcopy", "-i", models, model, "::/aios/models/tiny.gguf"], check=True)
subprocess.run(["mcopy", "-i", models, pkg, "::/aios/learn/pkg.zip"], check=True)
EXTRA = ["-drive", f"format=raw,file={models},if=none,id=models", "-device", "ide-hd,drive=models,bus=ide.1"]
fails = []


def boot(keep):
    vm = Vm("sata:" + disk, OUT, 2048, 4, None, EXTRA, keep_vars=keep)
    if vm.wait_for("AIOS-READY", 180) != "ok":
        fails.append("boot")
    time.sleep(1.0)
    return vm


def wait_n(vm, pat, n, timeout):
    """Like wait, but until the pattern has matched n times."""
    m = []
    for _ in range(timeout):
        m = re.findall(pat, vm.log())
        if len(m) >= n or "AI-OS CRASH" in vm.log():
            return m
        time.sleep(1)
    return m


def wait(vm, pat, timeout):
    for _ in range(timeout):
        m = re.findall(pat, vm.log())
        if m or "AI-OS CRASH" in vm.log():
            return m
        time.sleep(1)
    return []


vm = boot(False)
vm.type("set learn_eval_steps=6\n")
time.sleep(0.5)
vm.type("learn selftest\n")
vm.type("llm load\n")
if vm.wait_for("llm: loaded", 120) != "ok":
    fails.append("load")
time.sleep(2)
vm.type("learn import /aios/learn/pkg.zip\n")
imp = wait(vm, r"learn: imported [^\n]*", 120)
print(imp[0] if imp else "no import")
if not imp or "2 chapters" not in imp[0] or "44 training" not in imp[0]:
    # 48 training, 2 held out per chapter (n >= 10) -> 44; eval: 2 val + 2 final
    fails.append("import counts")
if not wait(vm, r"learn: baseline: [^\n]*", 900):
    fails.append("baseline")
vm.type("remember The test machine's favourite colour is teal.\n")
if not wait(vm, r"learn: fact \d+ joins the training", 600):
    fails.append("fact joins the package training")
steps = wait(vm, r"learn: step (\d+) chapter", 900)
for _ in range(600):
    steps = [int(s) for s in re.findall(r"learn: step (\d+) chapter", vm.log())]
    if steps and max(steps) >= 8:
        break
    time.sleep(1)
if not steps or max(steps) < 8:
    fails.append("training steps")
if not re.search(r"learn: step 6: validation", vm.log()):
    fails.append("evaluation round")
vm.type("learn save\n")
saved = []
for _ in range(120):
    saved = [int(s) for s in re.findall(r"learn: saved at step (\d+)", vm.log())]
    if saved and max(saved) >= 8:
        break
    time.sleep(1)
at = max(saved) if saved else 0
print("saved at step", at)
if at < 8:
    fails.append("save")
vm.shot("before-poweroff")
log1 = vm.log()
# power off without shutting down
vm.proc.kill()
vm.proc.wait()
# a later save may land between the check above and the power-off: the
# last one in the log is what the disk holds
saved = [int(s) for s in re.findall(r"learn: saved at step (\d+)", vm.log())]
if saved:
    at = max(saved)
# the id comes from the file name (pkg.zip -> pkg)
st = subprocess.run(["mdir", "-i", models, "::/aios/learn/pkg"], capture_output=True, text=True).stdout
if "state" not in st or "job" not in st:
    fails.append("state files on disk")
vm = boot(True)
vm.type("llm load\n")
res = wait(vm, r"learn: resumed pkg at step (\d+)", 300)
print("resumed at step", res[0] if res else "none")
if not res or int(res[0]) != at:
    fails.append("resume step")
more = []
for _ in range(600):
    more = [int(s) for s in re.findall(r"learn: step (\d+) chapter", vm.log())]
    if more:
        break
    time.sleep(1)
if not more or min(more) != at + 1:
    fails.append(f"continued at {min(more) if more else None}, expected {at + 1}")
# another model: it starts the package anew, the first model's progress is
# set aside; back on the first model, its progress is back
n0 = len(re.findall(r"learn: step \d+ chapter", vm.log()))
vm.type("llm load 1:/aios/other/tiny2.gguf\n")
if not wait(vm, r"model changed from AIOS tiny test to AIOS tiny two; it starts the package from the beginning", 300):
    fails.append("switch to a second model")
vm.type("llm load\n")
if not wait(vm, r"model is AIOS tiny test; its earlier progress with this model is back", 300):
    fails.append("switch back")
# the resume after the reboot is already in the log: wait for the second
back = wait_n(vm, r"learn: resumed pkg at step (\d+)", 2, 300)
if len(back) < 2 or int(back[-1]) < at:
    fails.append(f"progress after switching back: {back}")
# retiring the package: nothing is learned after it, the reason is kept
vm.type("learn retire test of retirement\n")
if not wait(vm, r"learn: package \S+ retired: test of retirement", 120):
    fails.append("learn retire")
steps = len(re.findall(r"learn: step \d+ chapter", vm.log()))
time.sleep(20)
if len(re.findall(r"learn: step \d+ chapter", vm.log())) > steps:
    fails.append("still learning after retire")
# ... and choosing it again brings it back (the rest of the test trains)
resumed = len(re.findall(r"learn: resumed pkg at step", vm.log()))
vm.type("learn use pkg\n")
for _ in range(300):
    if len(re.findall(r"learn: resumed pkg at step", vm.log())) > resumed or "AI-OS CRASH" in vm.log():
        break
    time.sleep(1)
if len(re.findall(r"learn: resumed pkg at step", vm.log())) <= resumed:
    fails.append("learn use after retire")
# the UI core lends its idle time (no wait for the test) ...
vm.type("set ui_ai_idle_min=0\n")
vm.type("set learn_prof=on\n")
if not wait(vm, r"helpers (?:service and UI cores help|UI core helps)", 600):
    fails.append("UI core never helped")
# ... and a crash in its share stops only the AI, never the UI
vm.type("llm uicrash\n")
if not wait(vm, r"AI job fault on the UI core \(contained\)", 300):
    fails.append("UI-core fault not contained")
time.sleep(2)
a = vm.shot("after-ui-fault")
vm.type("help\n")
time.sleep(2)
b = vm.shot("ui-alive")
if open(a, "rb").read() == open(b, "rb").read() or "AI-OS CRASH" in vm.log():
    fails.append("UI dead after the contained fault")
vm.type("open learning\n")
time.sleep(2)
vm.shot("learning-center")
log = vm.log()
if "allocator self-test ok" not in log1:
    fails.append("allocator self-test")
if "self-test FAILED" in log1 or "AI core fault" in log1 + log or "AI-OS CRASH" in log1 + log:
    fails.append("fault or self-test")
vm.quit()
print("training package test:", "PASS" if not fails else "FAIL " + ", ".join(fails))
