#!/bin/bash
# Full regression suite (QEMU, ~15 min under TCG). Prints one line per test.
cd "$(dirname "$0")/.."
make iso >/dev/null 2>&1 || { echo "build: FAIL"; exit 1; }
fails=0
run() { local out; out=$(timeout 700 "$@" 2>&1 | tail -1); echo "$out"; [[ "$out" == *PASS* ]] || fails=$((fails+1)); for p in $(pgrep -x qemu-system-x86); do kill "$p" 2>/dev/null; done; }
run python3 tools/test_install.py
run bash tools/test_remote.sh
run bash tools/test_persist.sh
run python3 tools/test_desktop.py
run python3 tools/test_apps.py
run python3 tools/test_dnd.py
run python3 tools/test_paint.py
run python3 tools/test_sheet.py
run python3 tools/test_menus.py
run python3 tools/test_game.py
run python3 tools/test_farm.py
run python3 tools/test_fish.py
run python3 tools/test_browser.py
run python3 tools/test_sound.py
run python3 tools/test_llm.py
run python3 tools/test_learnpkg.py
run python3 tools/test_engines.py
run python3 tools/test_kpack.py
run bash -c "cargo test --release --features std --manifest-path engine/Cargo.toml >/dev/null 2>&1 && echo engine tests: PASS || echo engine tests: FAIL"
run bash -c "cargo test --release --features std --manifest-path wlan/Cargo.toml >/dev/null 2>&1 && echo wlan tests: PASS || echo wlan tests: FAIL"
echo "failures: $fails"
exit $fails
