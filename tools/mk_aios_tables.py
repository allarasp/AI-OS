#!/usr/bin/env python3
"""Writes engine/data/juhans/tables/aios_commands.txt for the AI-OS guide
Juhan's engine: the console commands (with their help lines, from
kernel/src/ui/shell.rs) and the settings (every config::get key in the
kernel, with the descriptions below). --check fails if the file is stale."""
import os, re, sys
ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
OUT = os.path.join(ROOT, "engine/data/juhans/tables/aios_commands.txt")

# what each setting does ("set KEY=VALUE"); defaults in brackets
DESC = {
    "ai_cache": "answer a repeated question from memory when its answer cannot have changed (on/off) [on]",
    "ai_knowledge": "use the knowledge packages (library, recipes, engines) when answering (on/off) [on]",
    "ai_knowledge_exam": "examine newly imported knowledge packages when the AI is idle (on/off) [on]",
    "ai_cores": "how many CPU cores the local AI may claim [all it can]",
    "ai_engines": "the Juhans' engines: exact answers and checks without the language model (on/off) [on]",
    "ai_exam": "the automatic exam of new learned versions (on/off) [on]",
    "ai_guess": "prompt lookup decoding: faster answers by guessing tokens from the prompt (on/off) [on]",
    "ai_juhans": "route questions to the specialist Juhans (on/off) [on]",
    "ai_lookup": "look up names and concepts before answering a knowledge question (on/off) [on]",
    "ai_practice": "Juku's practice tasks when the machine is idle (on/off) [on]",
    "ai_reflex": "routine requests act at once without the model (on/off) [on]",
    "ai_skill_learn": "Juku writing new skills when idle (on/off) [on]",
    "ai_skills": "skills answer questions they recognise without the model (on/off) [on]",
    "autorun": "console commands to run after boot, separated by ;",
    "bg_ai": "the service core helps the AI's parallel work (on/off) [on]",
    "bg_core": "the background service core (on/off) [on]",
    "browser_history": "the browser keeps history (on/off) [on]",
    "browser_js": "JavaScript in the browser (on/off) [on]",
    "browser_view": "the browser's view mode",
    "dev": "the remote development service on port 7700 (on/off) [on]",
    "dev_token": "the pairing token of the development service (secret: never show it)",
    "game_mouse": "how fast the mouse turns in the games (Core Breach, Alexi talu, Alexi kalapüük), 1-10, or off for no mouse look [5]",
    "game_cores": "while a game window is in front the AI cores help draw it and background learning pauses (questions are still answered); off keeps the game on one core (on/off) [on]",
    "fish_test": "test keys in Alexi kalapüük: F7 jumps to the next place (Shift: +3 hours), F8 +3 hours, F9 a bite now, F10 the shop, F11 +100 kr, F12 finishes the task (on/off) [off]",
    "farm_test": "test keys in Alexi talu: F7 jumps to the next place (Shift: next day), F8 skips to evening/night/morning, F9 puts a monster in front, F10 opens the shops, F11 the giant zombie (Shift: a disguised skinwalker), F12 finishes the task (on/off) [off]",
    "home_city": "the home city for weather and local time [Tallinn]",
    "home_country": "the home country",
    "js_debug": "browser JavaScript debugging output (on/off) [off]",
    "learn_auto": "learning on its own when idle (on/off) [on]",
    "learn_ckpt_min": "minutes between learning checkpoints",
    "learn_eval_min": "minutes between evaluations during learning",
    "learn_eval_steps": "learning steps between evaluations",
    "learn_idle_min": "idle minutes before learning starts [10]",
    "learn_prof": "profile the learning kernels (on/off) [off]",
    "llm_autoload": "load the language model at boot (on/off) [on]",
    "llm_ctx": "the model's context length in tokens [4096]",
    "llm_max_tokens": "the longest answer in tokens [768; 2048 when thinking]",
    "llm_model": "which model file to load (part of its name)",
    "llm_temp": "the sampling temperature",
    "net_dns": "a fixed DNS server (instead of DHCP)",
    "net_gw": "a fixed gateway (instead of DHCP)",
    "net_ip": "a fixed address like 192.168.1.50/24 (instead of DHCP)",
    "net_lease": "the remembered DHCP lease (set by AI-OS)",
    "ntp": "set the clock from the network (on/off) [on]",
    "timezone": "the time zone",
    "ui_ai": "the UI's AI suggestions when idle (on/off) [on]",
    "ui_ai_idle_min": "idle minutes before the UI's AI suggestions [5]",
    "volume": "the sound volume 0-100",
    "wifi_auto": "join the saved Wi-Fi network at boot (on/off) [on]",
    "keyboard": "the keyboard layout: us or ee",
}

def build():
    shell = open(os.path.join(ROOT, "kernel/src/ui/shell.rs")).read()
    cmds = re.findall(r'^\s+\("([a-z][a-z0-9 _-]*)", "([^"]*)"\),', shell[shell.index("pub const COMMANDS"):shell.index("];", shell.index("pub const COMMANDS"))], re.M)
    run = shell[shell.index("pub fn run(line"):]
    words = set()
    for m in re.finditer(r'^        ((?:"[a-z?][a-z0-9_-]*"(?: \| )?)+) =>', run, re.M):
        words |= set(re.findall(r'"([a-z?][a-z0-9_-]*)"', m.group(1)))
    llm = shell[shell.index("fn llm(rest"):shell.index("pub fn run(line")]
    sub = set()
    for m in re.finditer(r'^        ((?:"[a-z][a-z0-9_-]*"(?: \| )?)+) =>', llm, re.M):
        sub |= set(re.findall(r'"([a-z][a-z0-9_-]*)"', m.group(1)))
    lc = shell[shell.index("fn learn_cmd("):]
    lc = lc[:lc.index("\n}\n")]
    lsub = set()
    for m in re.finditer(r'^        ((?:"[a-z][a-z0-9_-]*"(?: \| )?)+) =>', lc, re.M):
        lsub |= set(re.findall(r'"([a-z][a-z0-9_-]*)"', m.group(1)))
    keys = set()
    for dp, _, fs in os.walk(os.path.join(ROOT, "kernel/src")):
        for f in fs:
            if f.endswith(".rs"):
                keys |= set(re.findall(r'config::get\("([a-z_0-9]+)"\)', open(os.path.join(dp, f)).read()))
    keys.add("keyboard")
    out = ["# AI-OS console commands and settings, generated by tools/mk_aios_tables.py from the kernel source: do not edit.",
           "# C command|help line (the help list); W command word; L llm subcommand; R learn subcommand; S setting|what it does; M user manual line"]
    helped = set()
    for c, d in cmds:
        out.append("C%s|%s" % (c, d)); helped.add(c.split()[0])
    out += ["W" + w for w in sorted(words - helped - {"?"})]
    out += ["L" + w for w in sorted(sub)]
    out += ["R" + w for w in sorted(lsub)]
    missing = sorted(k for k in keys if k not in DESC)
    if missing:
        sys.exit("settings without a description in mk_aios_tables.py: " + ", ".join(missing))
    out += ["S%s|%s" % (k, DESC[k]) for k in sorted(keys)]
    # the user manual's lines, for "which command / how do I ..." questions
    man = open(os.path.join(ROOT, "engine/data/aios_manual.txt"), encoding="utf-8").read().splitlines()
    out += ["M" + l.strip() for l in man if l.strip()]
    return "\n".join(out) + "\n"

t = build()
if "--check" in sys.argv:
    if open(OUT).read() != t:
        sys.exit("aios_commands.txt is stale: run tools/mk_aios_tables.py")
    print("aios_commands.txt is current")
else:
    open(OUT, "w").write(t)
    print("wrote", OUT, len(t.splitlines()), "lines")
