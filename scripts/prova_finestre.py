"""Le schede di un workspace non si perdono: prova con Chrust vero, su un profilo temporaneo.

Ripete il guasto del 22 dicembre 2026: workspace LAVORO in uso con pagina di avvio "indirizzo",
finestre aggiuntive, chiusura della principale e riapertura. Uso:

    python scripts/prova_finestre.py [percorso di Chrust.exe]
"""

import ctypes
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes

ROOT = pathlib.Path(__file__).resolve().parents[1]
EXE = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/Chrust.exe")
START = "https://example.org/avvio"
WORK = [START, "https://example.org/b", "https://example.org/c", "https://example.org/d"]
problems = []


def check(ok, name, detail=""):
    print(("ok      " if ok else "FALLITO ") + name, detail if not ok else "")
    if not ok:
        problems.append(name)


def wait(test, seconds):
    end = time.time() + seconds
    while time.time() < end:
        if test():
            return True
        time.sleep(0.25)
    return bool(test())


def session(data):
    for _ in range(20):
        try:
            return json.loads((data / "session.json").read_text(encoding="utf-8"))
        except (OSError, ValueError):
            time.sleep(0.05)
    return {"ws": {}}


def urls(data, ws):
    return [t["url"] for t in session(data)["ws"].get(ws, {}).get("tabs", [])]


def close_window(pid):
    """Chiude come la X della finestra."""
    user = ctypes.windll.user32
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(h, _):
        p = wintypes.DWORD()
        user.GetWindowThreadProcessId(h, ctypes.byref(p))
        # solo la finestra del browser: chiudere quella di servizio di winit bloccherebbe Chrust
        if p.value == pid and user.IsWindowVisible(h) and user.GetWindowTextLengthW(h):
            found.append(h)
        return True

    user.EnumWindows(each, 0)
    for h in found:
        user.PostMessageW(h, 0x0010, 0, 0)
    return bool(found)


def main():
    data = pathlib.Path(tempfile.mkdtemp(prefix="Chrust-prova-finestre-"))
    env = {**os.environ, "CHRUST_DATA_DIR": str(data)}
    running = []

    def start(*args):
        p = subprocess.Popen([str(EXE), "--portable", *args], env=env)
        running.append(p)
        return p

    prefs = f'startup = "url"\nstartup_url = "{START}"\n'
    (data / "settings.toml").write_text(
        'onboarded = true\nclose_to_tray = false\nauto_update = false\nactive_workspace = "lavoro"\n'
        + prefs
        + '[[workspaces]]\nid = "personale"\nname = "Casa"\ncolor = [1, 2, 3]\nicon = "P"\n'
        + '[[workspaces]]\nid = "lavoro"\nname = "LAVORO"\ncolor = [21, 128, 61]\nicon = "L"\n'
        + "[workspaces.prefs]\n"
        + prefs,
        encoding="utf-8",
    )
    # come le sessioni vecchie: senza uid
    tabs = [{"url": u, "title": u[-1], "group": "Ufficio"} for u in WORK]
    home = [{"url": "https://example.org/casa", "title": "Casa"}]
    (data / "session.json").write_text(
        json.dumps({"version": 3, "active_ws": "lavoro", "ws": {
            "personale": {"active": 0, "tabs": home}, "lavoro": {"active": 1, "tabs": tabs}}}),
        encoding="utf-8",
    )
    try:
        one = start()
        check(wait(lambda: session(data).get("lineage"), 25), "prima finestra avviata")
        time.sleep(4)
        check(urls(data, "lavoro") == WORK, "avvio su un indirizzo: schede di LAVORO tutte presenti, nessuna copia", urls(data, "lavoro"))
        check(urls(data, "personale") == ["https://example.org/casa"], "schede dell'altro workspace presenti")
        two = start("--new-window", "--url", "https://example.org/due")
        check(wait(lambda: "https://example.org/due" in urls(data, "lavoro"), 20), "scheda della seconda finestra salvata")
        three = start("--new-window", "--url", "chrust://newtab")
        time.sleep(5)
        check(sorted(urls(data, "lavoro")) == sorted([*WORK, "https://example.org/due"]), "finestra vuota: niente cancellato", urls(data, "lavoro"))
        close_window(one.pid)
        check(wait(lambda: one.poll() is not None, 15), "finestra principale chiusa")
        close_window(two.pid)
        check(wait(lambda: two.poll() is not None, 15), "seconda finestra chiusa")
        check(len(urls(data, "lavoro")) == 5, "chiudere una finestra non chiude le schede", urls(data, "lavoro"))
        four = start()
        time.sleep(7)
        check(four.poll() is None, "Chrust riaperto con un'altra finestra ancora aperta")
        check(len(urls(data, "lavoro")) == 5, "dopo la riapertura: stesse schede", urls(data, "lavoro"))
        groups = session(data).get("groups", {}).get("lavoro/Ufficio", [])
        check([g["url"] for g in groups] == WORK, "gruppo Ufficio salvato con i suoi siti", groups)
        uids = [t["uid"] for w in session(data)["ws"].values() for t in w["tabs"]]
        check(len(uids) == len(set(uids)) and all(len(u) == 32 for u in uids), "nessuna scheda doppia")
        rev = session(data).get("rev")
        time.sleep(5)
        check(session(data).get("rev") == rev, "due finestre ferme non si rispondono a vuoto", f"{rev} -> {session(data).get('rev')}")
        check(three.poll() is None, "terza finestra ancora aperta")
    finally:
        for p in running:
            if p.poll() is None:
                p.kill()
                p.wait()
        time.sleep(1.5)
        if problems:
            print("dati della prova:", data)
        else:
            shutil.rmtree(data, ignore_errors=True)
    print("problemi:", len(problems))
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
