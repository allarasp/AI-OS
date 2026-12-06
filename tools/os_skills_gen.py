#!/usr/bin/env python3
"""Generate the OS-skill training conversations for the local AI.

Each line of the output is one exchange: optional history, the user's
request, the tool call it needs (or none), a realistic tool result and the
language. The final answers are written later by the model itself
(aiengine skills-train) and kept only if they pass checks. Places, names,
numbers and wording differ from engine/data/os_skills/bench.jsonl, which is
never used for training.

  python3 tools/os_skills_gen.py > engine/data/os_skills/train.jsonl
"""
import json
import random

R = random.Random(2026)

# (English name for the tool, Estonian nominative, Estonian "in X" form)
PLACES = [
    ("Tartu", "Tartu", "Tartus"), ("Viljandi", "Viljandi", "Viljandis"), ("Haapsalu", "Haapsalu", "Haapsalus"),
    ("Kuressaare", "Kuressaare", "Kuressaares"), ("Rakvere", "Rakvere", "Rakveres"), ("Võru", "Võru", "Võrus"),
    ("Tallinn", "Tallinn", "Tallinnas"), ("Paide", "Paide", "Paides"), ("Valga", "Valga", "Valgas"),
    ("Helsinki", "Helsingi", "Helsingis"), ("Riga", "Riia", "Riias"), ("Berlin", "Berliin", "Berliinis"),
    ("London", "London", "Londonis"), ("Paris", "Pariis", "Pariisis"), ("Stockholm", "Stockholm", "Stockholmis"),
    ("Oslo", "Oslo", "Oslos"), ("Madrid", "Madrid", "Madridis"),
]
COUNTRY = {"Helsinki": "Finland", "Riga": "Latvia", "Berlin": "Germany", "London": "United Kingdom", "Paris": "France",
           "Stockholm": "Sweden", "Oslo": "Norway", "Madrid": "Spain"}
COND = ["clear sky", "partly cloudy", "overcast", "light rain", "rain", "snow", "fog", "drizzle"]


def weather_result(place):
    country = COUNTRY.get(place, "Estonia")
    warm = place in ("Madrid", "Paris", "London")
    t = R.randint(6, 16) if warm else R.randint(-12, 6)
    c = R.choice(COND if t > 0 else ["snow", "overcast", "clear sky", "fog"])
    days = []
    for d in (6, 7, 8):
        lo = t - R.randint(1, 5)
        hi = t + R.randint(0, 4)
        dc = R.choice(COND if lo > 0 else ["snow", "overcast", "clear sky"])
        pr = 0.0 if dc in ("clear sky", "partly cloudy", "overcast", "fog") else round(R.uniform(0.3, 8), 1)
        days.append(f"2026-12-0{d}: {dc}, {lo}..{hi} °C, precipitation {pr} mm")
    return (f"{place}, {country} now (2026-12-06T13:30): {t} °C (feels {t - R.randint(2, 6)} °C), {c}, wind {R.randint(5, 35)} km/h, humidity {R.randint(60, 98)}%\n"
            + "\n".join(days) + "\n(source: open-meteo.com)")


def call(name, **args):
    return {"name": name, "arguments": args}


out = []


def add(q, tool, result, et, history=None):
    out.append({"q": q, "history": history or [], "call": tool, "result": result, "et": et})


# ---------------------------------------------------------------- weather
EN_W = ["Will it snow in {p} today?", "Should I take an umbrella in {p}?", "How cold is it in {p} right now?",
        "What's it like outside in {p}?", "Is it sunny in {p} today?", "Tell me the forecast for {p}.",
        "Do I need gloves in {p} this afternoon?", "Is the weather in {p} good for a walk?"]
ET_W = ["Kas {i} sajab täna lund?", "Kas {i} on vaja vihmavarju?", "Kui külm {i} praegu on?",
        "Milline ilm {i} täna on?", "Kas {i} paistab täna päike?", "Räägi mulle {i} ilmast.",
        "Kas {i} on täna jalutamiseks hea ilm?", "Kui soe {i} praegu on?"]
for _ in range(16):
    p, ee, i = R.choice(PLACES)
    add(R.choice(EN_W).format(p=p), call("get_weather", place=p), weather_result(p), False)
for _ in range(16):
    p, ee, i = R.choice(PLACES)
    add(R.choice(ET_W).format(i=i), call("get_weather", place=p), weather_result(p), True)
for _ in range(5):
    p, ee, i = R.choice(PLACES)
    h = [["user", f"How is the weather in {p}?"], ["assistant", f"In {p} it is {R.randint(-5, 5)} °C and overcast right now."]]
    add(R.choice(["And tomorrow?", "What about tomorrow?", "And the day after?"]), call("get_weather", place=p), weather_result(p), False, h)
for _ in range(5):
    p, ee, i = R.choice(PLACES)
    h = [["user", f"Milline ilm {i} on?"], ["assistant", f"{ee} on praegu {R.randint(-5, 5)} °C ja pilves."]]
    add(R.choice(["Aga homme?", "Ja homme?", "Kuidas ülehomme on?"]), call("get_weather", place=p), weather_result(p), True, h)

# ---------------------------------------------------------------- apps
APPS_EN = [("paint", ["I feel like sketching, open something to draw with.", "Get me the paint program.", "Can I draw a picture somewhere?"]),
           ("notes", ["Show me my notes.", "I want to write something down, open the editor.", "Pull up the notes app."]),
           ("files", ["Let me browse my files.", "Show the file browser.", "Where can I see my documents?"]),
           ("calculator", ["I need to do some sums, open the calculator.", "Get the calculator up."]),
           ("monitor", ["Show me how busy the processor is.", "Open the thing that shows CPU and memory use."]),
           ("settings", ["I want to change the settings.", "Take me to the system settings."]),
           ("browser", ["I want to browse the web.", "Open a web page window."]),
           ("sheets", ["I need a table for my expenses.", "Open the spreadsheet program."])]
APPS_ET = [("paint", ["Tahan pilti joonistada, ava midagi joonistamiseks.", "Pane joonistusprogramm käima."]),
           ("notes", ["Näita mu märkmeid.", "Tahan midagi kirja panna, ava märkmik."]),
           ("files", ["Näita mulle mu faile.", "Ava failide aken."]),
           ("calculator", ["Mul on vaja arvutada, too kalkulaator ette.", "Ava kalkulaator."]),
           ("monitor", ["Näita, kui koormatud protsessor on.", "Ava süsteemi jälgija."]),
           ("settings", ["Tahan seadeid muuta.", "Vii mind seadetesse."]),
           ("browser", ["Tahan internetis ringi vaadata.", "Ava veebilehitseja."]),
           ("sheets", ["Mul on vaja tabelit oma kulude jaoks.", "Ava tabelarvutus."])]
for app, qs in APPS_EN:
    for q in qs:
        add(q, call("open_app", app=app), f"{app} is open", False)
for app, qs in APPS_ET:
    for q in qs:
        add(q, call("open_app", app=app), f"{app} is open", True)

# ---------------------------------------------------------------- notes
NOTES_EN = ["Write down that the car needs new tyres.", "Save a note: pick up the parcel on Tuesday.",
            "Please note that the meeting moved to 3 pm.", "Keep a note of this: the wifi password is on the router.",
            "Put on a note: buy batteries, light bulbs and tape.", "Remember in a note that Peter's birthday is on 14 March.",
            "Make me a to-do list: wash the car, pay rent, call the bank.", "Note down the book title: The Master and Margarita."]
NOTES_ET = ["Pane kirja, et autole on vaja uusi rehve.", "Salvesta märge: teisipäeval pakk ära tuua.",
            "Kirjuta üles, et koosolek on kell 15.", "Tee märge: osta patareisid, pirne ja teipi.",
            "Pane kirja, et Peetri sünnipäev on 14. märtsil.", "Tee mulle tegevuste nimekiri: auto pesta, üür maksta, pangale helistada.",
            "Kirjuta märkmesse raamatu pealkiri: Meister ja Margarita."]
for q in NOTES_EN:
    text = q.split(":", 1)[1].strip() if ":" in q else q.split(" that ", 1)[-1].rstrip(".")
    name = "_".join(text.split()[:4]).strip(".,")
    add(q, call("make_note", text=text), f"saved /notes/{name}.txt and opened it in Notes", False)
for q in NOTES_ET:
    text = q.split(":", 1)[1].strip() if ":" in q else q.split(", et ", 1)[-1].rstrip(".")
    name = "_".join(text.split()[:4]).strip(".,")
    add(q, call("make_note", text=text), f"saved /notes/{name}.txt and opened it in Notes", True)

# ---------------------------------------------------------------- calculate
for _ in range(7):
    a, b = R.randint(12, 90), R.randint(3, 40)
    q, e = R.choice([
        (f"What is {b} percent of {a * 10}?", f"{a * 10}*{b}/100"),
        (f"If one ticket costs {a} euros, how much do {b} tickets cost?", f"{a}*{b}"),
        (f"Split {a * b} euros between {b} people, how much each?", f"{a * b}/{b}"),
        (f"How many minutes are there in {b} hours?", f"{b}*60"),
    ])
    add(q, call("calculate", expression=e), f"{e} = {eval(e):g}", False)
for _ in range(7):
    a, b = R.randint(12, 90), R.randint(3, 40)
    q, e = R.choice([
        (f"Mis on {b} protsenti {a * 10}-st?", f"{a * 10}*{b}/100"),
        (f"Kui pilet maksab {a} eurot, palju maksavad {b} piletit?", f"{a}*{b}"),
        (f"Jaga {a * b} eurot {b} inimese vahel, palju igaühele?", f"{a * b}/{b}"),
        (f"Mitu minutit on {b} tunnis?", f"{b}*60"),
    ])
    add(q, call("calculate", expression=e), f"{e} = {eval(e):g}", True)

# ---------------------------------------------------------------- web search
SEARCH = [
    ("How much does a litre of diesel cost in Estonia now?", "diesel price Estonia", "1. Kütusehinnad täna - Alexela\n   https://www.alexela.ee/kutusehinnad\n   Diisel 1.589 €/l, 95 bensiin 1.679 €/l (6.12.2026)", False),
    ("What's the price of bitcoin today?", "bitcoin price today", "1. Bitcoin price today - CoinDesk\n   https://www.coindesk.com/price/bitcoin\n   BTC 71 240 USD, down 1.8% in 24 hours", False),
    ("When does the next train leave from Tallinn to Tartu?", "train Tallinn Tartu timetable", "1. Elron sõiduplaan Tallinn - Tartu\n   https://elron.ee\n   Next departures: 14:05 (express, 1 h 59 min), 15:37, 17:10", False),
    ("Any news about the Rail Baltica project?", "Rail Baltica news", "1. Rail Baltica - ERR News\n   https://news.err.ee/rail-baltica\n   Construction of the Ülemiste terminal continues; the main line is planned to open in 2030.", False),
    ("What's the latest stable version of the Linux kernel?", "latest stable Linux kernel version", "1. The Linux Kernel Archives\n   https://www.kernel.org\n   stable: 6.18.4 (2026-12-02), mainline: 6.19-rc1", False),
    ("How many people live in Tartu?", "Tartu population", "1. Tartu - Wikipedia\n   https://en.wikipedia.org/wiki/Tartu\n   Tartu is the second largest city of Estonia, with a population of about 97,000.", False),
    ("Search the web for cheap flights from Tallinn to Barcelona.", "cheap flights Tallinn Barcelona", "1. Tallinn to Barcelona flights - Skyscanner\n   https://www.skyscanner.net\n   From 89 € return in January, direct flights twice a week", False),
    ("Look up what time the sun sets in Tallinn today.", "sunset time Tallinn today", "1. Sunrise and sunset in Tallinn\n   https://www.timeanddate.com/sun/estonia/tallinn\n   6 December: sunrise 09:07, sunset 15:20, day length 6 h 13 min", False),
    ("Palju maksab täna liiter diislit?", "diisli hind Eesti", "1. Kütusehinnad täna - Alexela\n   https://www.alexela.ee/kutusehinnad\n   Diisel 1.589 €/l, 95 bensiin 1.679 €/l (6.12.2026)", True),
    ("Millal läheb järgmine rong Tallinnast Tartusse?", "rong Tallinn Tartu sõiduplaan", "1. Elron sõiduplaan Tallinn - Tartu\n   https://elron.ee\n   Järgmised väljumised: 14:05 (kiirrong, 1 h 59 min), 15:37, 17:10", True),
    ("Mitu inimest elab Tartus?", "Tartu rahvaarv", "1. Tartu - Vikipeedia\n   https://et.wikipedia.org/wiki/Tartu\n   Tartu on Eesti suuruselt teine linn, rahvaarv umbes 97 000.", True),
    ("Mis kell täna Tallinnas päike loojub?", "päikeseloojang Tallinn täna", "1. Päikesetõus ja -loojang Tallinnas\n   https://www.timeanddate.com/sun/estonia/tallinn\n   6. detsember: päikesetõus 09:07, loojang 15:20", True),
    ("Otsi internetist odavaid lende Tallinnast Barcelonasse.", "odavad lennud Tallinn Barcelona", "1. Tallinn - Barcelona lennud - Skyscanner\n   https://www.skyscanner.net\n   Alates 89 € edasi-tagasi jaanuaris, otselennud kaks korda nädalas", True),
    ("Mis on bitcoini hind täna?", "bitcoin hind täna", "1. Bitcoin price today - CoinDesk\n   https://www.coindesk.com/price/bitcoin\n   BTC 71 240 USD, 24 tunniga -1,8%", True),
    ("Mis uudist on Rail Balticu kohta?", "Rail Baltica uudised", "1. Rail Baltica - ERR\n   https://www.err.ee/rail-baltica\n   Ülemiste terminali ehitus jätkub; põhiliin peaks avatama 2030. aastal.", True),
]
for q, query, res, et in SEARCH:
    add(q, call("web_search", query=query), res, et)

# ---------------------------------------------------------------- this computer
SYS = ("date and time: Sunday 6 December 2026, 13:30 (EET)\nuptime: {up} min\ncomputer: HP EliteDesk 800 G2 DM 35W\n"
       "CPU: Intel(R) Core(TM) i5-6500T CPU @ 2.50GHz (4 cores, 2500-3100 MHz), load {load}%, 2900 MHz now\n"
       "memory: 7869 MB total, {free} MB free\nCPU temperature: {temp} °C\nCPU power: 6.8 W\ndisk volume 0: AIOS (114472 MB)\n"
       "network: up, 192.168.1.235/24 via 192.168.1.1\nlocal AI: Huihui Qwen3 4B Instruct 2507 Abliterated on 3 cores, 4.5 tok/s\n"
       "Claude: not connected\noperating system: AI-OS (written from scratch in Rust, no Linux)")
SYS_Q = [("Is the processor busy right now?", False), ("How long has the computer been running?", False),
         ("Is there enough free RAM to run something big?", False), ("What's the network address of this machine?", False),
         ("How many watts is the CPU using?", False), ("Is the fan going to spin up, how hot is it?", False),
         ("Kui kaua see arvuti juba töötab?", True), ("Kas protsessor on praegu hõivatud?", True),
         ("Kas mälu on piisavalt vaba?", True), ("Mis on selle masina võrguaadress?", True),
         ("Mitu vatti protsessor tarbib?", True), ("Kas arvuti on kuum?", True)]
for q, et in SYS_Q:
    add(q, call("system_info"), SYS.format(up=R.randint(5, 900), load=R.randint(1, 60), free=R.randint(2500, 6000), temp=R.randint(35, 70)), et)

# ---------------------------------------------------------------- remember
REM = [("My wife's name is Liis.", "The user's wife is called Liis.", False), ("I work as a teacher.", "The user works as a teacher.", False),
       ("Just so you know, I'm vegetarian.", "The user is vegetarian.", False), ("My car is a blue Škoda Octavia.", "The user's car is a blue Škoda Octavia.", False),
       ("I usually wake up at 6 in the morning.", "The user usually wakes up at 6 in the morning.", False),
       ("My son Karl plays football.", "The user's son Karl plays football.", False), ("I don't drink coffee, only tea.", "The user drinks tea, not coffee.", False),
       ("Call me Al, that's what my friends say.", "The user wants to be called Al.", False),
       ("Mu naise nimi on Liis.", "Kasutaja naise nimi on Liis.", True), ("Ma töötan õpetajana.", "Kasutaja töötab õpetajana.", True),
       ("Igaks juhuks: ma olen taimetoitlane.", "Kasutaja on taimetoitlane.", True), ("Mu poeg Karl mängib jalgpalli.", "Kasutaja poeg Karl mängib jalgpalli.", True),
       ("Ma ärkan tavaliselt kell kuus.", "Kasutaja ärkab tavaliselt kell kuus.", True), ("Ma ei joo kohvi, ainult teed.", "Kasutaja joob teed, mitte kohvi.", True),
       ("Mu kassi nimi on Miisu.", "Kasutaja kassi nimi on Miisu.", True)]
for i, (q, fact, et) in enumerate(REM):
    add(q, call("remember", fact=fact), f"saved as fact #{11 + i} (the user can confirm it)", et)

# ---------------------------------------------------------------- files
add("What's in my documents folder?", call("list_files", path="/aios/files"), "0:/aios/files\n  report.txt  2.1 KB\n  photo.bmp  1.3 MB\n  budget.csv  880 bytes", False)
add("Show me the text of /notes/shopping.txt.", call("read_file", path="/notes/shopping.txt"), "milk\nbread\napples", False)
add("Mis on mu märkmete kaustas?", call("list_files", path="/notes"), "0:/notes\n  shopping.txt  41 bytes\n  todo.txt  95 bytes", True)
add("Loe mulle ette fail /notes/todo.txt.", call("read_file", path="/notes/todo.txt"), "1. maksa arved\n2. vii prügi välja", True)
add("Open that note.", call("open_app", app="notes", path="/notes/pick_up_the_parcel.txt"), "notes is open",
    False, [["user", "Save a note: pick up the parcel."], ["assistant", "Saved the note as /notes/pick_up_the_parcel.txt and opened it in Notes."]])
add("Ava see märge uuesti.", call("open_app", app="notes", path="/notes/osta_leiba.txt"), "notes is open",
    True, [["user", "Tee märge: osta leiba."], ["assistant", "Märge salvestatud (/notes/osta_leiba.txt) ja avatud märkmetes."]])

# ---------------------------------------------------------------- no tool (the model's own answer is kept)
NONE = [("What does a CPU do, in one sentence?", False), ("Write a haiku about autumn leaves.", False), ("Good morning!", False),
        ("What is the difference between RAM and a hard disk?", False), ("Give me three tips for sleeping better.", False),
        ("Thank you!", False), ("Who wrote Romeo and Juliet?", False), ("How many continents are there?", False),
        ("Tell me a short joke about computers.", False), ("What is 7 times 8?", False), ("What language is spoken in Brazil?", False),
        ("Tere hommikust!", True), ("Aitäh abi eest!", True), ("Mis on Rootsi pealinn?", True), ("Selgita ühe lausega, mis on internet.", True),
        ("Kirjuta lühike luuletus merest.", True), ("Mitu päeva on aastas?", True), ("Anna mulle kolm nõuannet paremaks uneks.", True)]
for q, et in NONE:
    add(q, None, "", et)

R.shuffle(out)
for o in out:
    print(json.dumps(o, ensure_ascii=False))
