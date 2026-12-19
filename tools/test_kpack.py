#!/usr/bin/env python3
"""Knowledge package test: a tiny model and a small package (the reasoning
package's engine, one recipe, a library page, a 3-question exam) on a
second SATA disk. AI-OS imports it (the engine's tests run in the kernel),
lists it, takes its exam with and without it when idle (the engine answers
the exam, the tiny model cannot: the package must be kept), answers a
question with the package engine, keeps the registry over a reboot, and
turns the package off and removes it."""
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
OUT = "build/test-kpack"
os.makedirs(OUT, exist_ok=True)
ENGINE = "engine/target/release/aiengine"
subprocess.run(["cargo", "build", "--release", "--features", "std", "--manifest-path", "engine/Cargo.toml"], check=True, capture_output=True)
model = os.path.join(OUT, "tiny.gguf")
subprocess.run([ENGINE, "mktiny", "bytes", model, "--layers", "2", "--dim", "128"], check=True, capture_output=True)

manifest = {"format": "aios-knowledge/1", "id": "testpack", "title": "Test package", "version": "0.1.0",
            "description": "test", "license": "CC0-1.0", "sources": ["test"], "languages": ["en"]}
recipe = {"id": "ratio", "title": "Ratios", "when": ["5 apples cost 2 euros; what do 20 cost?", "Flour for 10 people if 4 need 300 g?"],
          "keywords": ["ratio", "per"], "method": "program", "steps": ["find the unit rate", "multiply"],
          "examples": [{"q": "3 pens cost 2 euros; 27 pens?", "work": "console.log(27 * 2 / 3)", "answer": "18 euros"}]}
exam = [{"q": "How many times does the letter e appear in the word 'cheesecake'?", "must": [["#4"]], "kind": "string"},
        {"q": "Write the word 'kernel' backwards.", "must": [["lenrek"]], "kind": "string"},
        {"q": "What is the next number: 4, 7, 10, 13, ?", "must": [["#16"]], "kind": "sequence"}]
buf = io.BytesIO()
with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("testpack/manifest.json", json.dumps(manifest))
    z.writestr("testpack/recipes/r.jsonl", json.dumps(recipe) + "\n")
    z.writestr("testpack/library/notes.md", "# Unit rates\n\nDivide first, then multiply.\n")
    z.writestr("testpack/engines/logic.js", open("packages/reasoning/engines/logic.js", encoding="utf-8").read())
    z.writestr("testpack/exam.jsonl", "".join(json.dumps(c) + "\n" for c in exam))
pkg = os.path.join(OUT, "testpack.zip")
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
subprocess.run(["mmd", "-i", models, "::/aios", "::/aios/models", "::/aios/know"], check=True)
subprocess.run(["mcopy", "-i", models, model, "::/aios/models/tiny.gguf"], check=True)
subprocess.run(["mcopy", "-i", models, pkg, "::/aios/know/testpack.zip"], check=True)
EXTRA = ["-drive", f"format=raw,file={models},if=none,id=models", "-device", "ide-hd,drive=models,bus=ide.1"]
fails = []


def boot(keep):
    vm = Vm("sata:" + disk, OUT, 2048, 4, None, EXTRA, keep_vars=keep)
    if vm.wait_for("AIOS-READY", 180) != "ok":
        fails.append("boot")
    time.sleep(1.0)
    return vm


def wait(vm, pat, timeout):
    for _ in range(timeout):
        m = re.findall(pat, vm.log())
        if m or "AI-OS CRASH" in vm.log():
            return m
        time.sleep(1)
    return []


vm = boot(False)
vm.type("set llm_max_tokens=24\n")
time.sleep(0.5)
vm.type("learn import /aios/know/testpack.zip\n")
if not wait(vm, r"know: engine testpack\.logic: (\d+)/\1 tests pass", 120):
    fails.append("engine tests at import")
if not wait(vm, r"know: imported testpack", 60):
    fails.append("import")
vm.type("llm load\n")
if vm.wait_for("llm: loaded", 120) != "ok":
    fails.append("load")
# the exam: 3 questions, each without and with the package
res = []
for _ in range(1500):
    res = re.findall(r"know: exam testpack q(\d) (with|without): (right|wrong)", vm.log())
    if len(res) >= 6 or "AI-OS CRASH" in vm.log():
        break
    time.sleep(1)
print("exam:", res)
with_ok = sum(1 for r in res if r[1] == "with" and r[2] == "right")
if len(res) < 6 or with_ok < 3:
    fails.append(f"exam ({len(res)} answers, {with_ok} right with the package)")
if not wait(vm, r"know: testpack exam: \d -> 3 of 3 with the package", 60):
    fails.append("verdict: kept")
# a question the package engine answers, without the model
vm.type("llm How many times does the letter s appear in the word 'mississippi'?\n")
if not wait(vm, r"llm: engine testpack\.logic answered", 120):
    fails.append("package engine answer")
vm.type("learn off testpack\n")
time.sleep(2)
vm.type("open learning\n")
time.sleep(3)
vm.shot("learning-center")
vm.quit()
shutil.copy(os.path.join(OUT, "serial.log"), os.path.join(OUT, "serial-boot1.log"))
# the registry survives a reboot; the package stays off
vm = boot(True)
vm.type("learn packages\n")
time.sleep(3)
vm.shot("packages-after-reboot")
reg = subprocess.run(["mtype", "-i", models, "::/aios/know/registry.tsv"], capture_output=True, text=True).stdout
print("registry:", reg.strip())
if not re.search(r"^testpack\t0\.1\.0\tTest package\toff\t[0-3]/3\t3/3", reg, re.M):
    fails.append("registry")
vm.type("learn remove testpack\n")
time.sleep(3)
vm.quit()
st = subprocess.run(["mdir", "-b", "-i", models, "::/aios/know/installed"], capture_output=True, text=True).stdout
if "testpack" in st.lower():
    fails.append("installed copy not removed")
if "testpack.zip" not in subprocess.run(["mdir", "-b", "-i", models, "::/aios/know"], capture_output=True, text=True).stdout.lower():
    fails.append("the imported original was removed")
reg = subprocess.run(["mtype", "-i", models, "::/aios/know/registry.tsv"], capture_output=True, text=True).stdout
if "testpack" in reg:
    fails.append("remove")
log = vm.log()
if "AI-OS CRASH" in log or "AI core fault" in log:
    fails.append("fault")
print("knowledge package test:", "PASS" if not fails else "FAIL " + ", ".join(fails))
