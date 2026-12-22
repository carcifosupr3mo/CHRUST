"""Prova reale dell'aggiornamento in installazioni temporanee, senza toccare Chrust e i suoi dati.

Compila Chrust con la funzione `update-test` (versione, chiave e guasto decisi alla compilazione),
pubblica release finte su 127.0.0.1 e controlla che:
  buona       la nuova versione si installa e viene confermata;
  firma       un file firmato da altri viene rifiutato;
  manomesso   un file diverso da quello firmato viene rifiutato;
  avvio       una versione che va in crash prima della finestra torna alla precedente;
  finestra    una versione che va in crash al primo disegno torna alla precedente;
  link        aprire altri link durante la prova non fa annullare una versione buona;
  spento      con il sorvegliante interrotto (PC spento) la versione difettosa si annulla da sola.

Uso:  python scripts/prova_aggiornamento.py [--senza-compilare]
"""

import concurrent.futures
import hashlib
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
WORK = pathlib.Path(tempfile.gettempdir()) / "chrust-prova-aggiornamento"
BUILDS = WORK / "build"
PASSWORD = "password di prova usa e getta"
OLD = "1.0.0"
VERSIONS = {"buona": ("2.0.0", ""), "avvio": ("2.0.1", "avvio"), "finestra": ("2.0.2", "finestra")}
SESSION = {
    "version": 3,
    "active_ws": "personale",
    "ws": {"personale": {"active": 0, "tabs": [
        # con un gruppo: una pagina vuota senza gruppo resta della finestra e non si salva
        {"url": "chrust://newtab", "title": "Prima", "group": "Lavoro"},
        {"url": "https://example.org/", "title": "Seconda", "group": "Lavoro"},
    ]}},
}
SETTINGS = 'onboarded = true\nlow_ram_checked = true\nclose_to_tray = false\nhome_greeting = "ciao"\n'
RULES = json.dumps([{
    "id": "r1", "name": "Prova", "enabled": False,
    "when": {"tipo": "site", "domains": ["example.org"]}, "then": [{"tipo": "mute"}],
}])


def run(cmd, **kw):
    r = subprocess.run(cmd, cwd=ROOT, text=True, capture_output=True, **kw)
    if r.returncode != 0:
        sys.exit(f"{cmd}\n{r.stdout[-2000:]}\n{r.stderr[-4000:]}")
    return r.stdout


def signer(*args):
    exe = ROOT / "target" / "debug" / "chrust-firma.exe"
    return run([str(exe), *map(str, args)], input=f"{PASSWORD}\n{PASSWORD}\n")


def new_key(name):
    key = WORK / f"{name}.key"
    out = signer("chiave", "--file", key)
    return key, [l for l in out.split() if len(l) == 64][-1]


def build(pub):
    BUILDS.mkdir(parents=True, exist_ok=True)
    for name, version, fault in [("vecchia", OLD, ""), *((n, v, f) for n, (v, f) in VERSIONS.items())]:
        env = os.environ | {
            "CHRUST_TEST_PUBKEY": pub,
            "CHRUST_TEST_VERSION": version,
            "CHRUST_TEST_FAULT": fault,
        }
        run(["cargo", "build", "-q", "-p", "app", "--features", "update-test"], env=env)
        shutil.copy2(ROOT / "target" / "debug" / "Chrust.exe", BUILDS / f"{name}.exe")


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def publish(releases, port, name, exe, version, key, tamper=False):
    """Release finta `name`: eseguibile, impronta, firma e manifesto come quello di GitHub."""
    base = f"http://127.0.0.1:{port}/{name}/"
    folder = releases / name / f"v{version}"
    folder.mkdir(parents=True)
    target = folder / "Chrust.exe"
    shutil.copy2(exe, target)
    signer("firma", "--chiave", key, "--exe", target, "--versione", version)
    digest = sha(target)
    if tamper:
        with target.open("r+b") as f:
            f.seek(4096)
            f.write(b"\0MANOMESSO\0")
    (folder / "Chrust.exe.sha256").write_text(f"{digest}  Chrust.exe\n")
    files = ["Chrust.exe", "Chrust.exe.sha256", "Chrust.exe.sig"]
    manifest = {"tag_name": f"v{version}", "body": "prova", "assets": [
        {"name": f, "size": (folder / f).stat().st_size, "browser_download_url": f"{base}v{version}/{f}"}
        for f in files
    ]}
    (releases / name / "latest.json").write_text(json.dumps(manifest))
    return base


def powershell(script):
    return subprocess.run(["powershell", "-NoProfile", "-Command", script], text=True, capture_output=True).stdout


def processes(folder):
    """PID dei soli processi avviati da questa installazione temporanea."""
    out = powershell(f"Get-Process | Where-Object {{ $_.Path -like '{folder}\\*' }} | ForEach-Object Id")
    return [int(p) for p in out.split()]


def wait(cond, seconds):
    t0 = time.time()
    while time.time() - t0 < seconds:
        if cond():
            return True
        time.sleep(0.3)
    return False


def scenario(name, base, expect_version):
    """Restituisce (nome, problemi). `expect_version` None = deve restare la versione vecchia."""
    app, data = WORK / name / "app", WORK / name / "dati"
    app.mkdir(parents=True)
    data.mkdir()
    exe = app / "Chrust.exe"
    shutil.copy2(BUILDS / "vecchia.exe", exe)
    (data / "settings.toml").write_text(SETTINGS)
    (data / "session.json").write_text(json.dumps(SESSION))
    (data / "rules.json").write_text(RULES)
    old = sha(exe)
    env = os.environ | {
        "CHRUST_DATA_DIR": str(data),
        "CHRUST_TEST_RELEASES": base,
        "LOCALAPPDATA": str(WORK / name),
    }
    log = data / "logs" / "aggiornamenti.log"
    pending = data / "update" / "pending.json"
    said = lambda text: log.exists() and text in log.read_text(encoding="utf-8")
    problems = []

    def check(ok, what):
        if not ok:
            problems.append(what)

    start = lambda *args: subprocess.Popen([str(exe), *args], env=env, cwd=app)
    start("--portable")
    try:
        if name == "link":
            check(wait(lambda: said("scambio eseguito"), 40), "aggiornamento non partito")
            for _ in range(4):
                start("--portable", "https://example.org/aperto")
                time.sleep(1)
        if name == "spento":
            check(wait(lambda: said("scambio eseguito"), 40), "aggiornamento non partito")
            for pid in processes(app):
                subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True)
            for _ in range(8):  # l'utente riprova ad aprire Chrust
                if said("ripristinata la versione"):
                    break
                p = start("--portable")
                wait(lambda: p.poll() is not None, 8)
                time.sleep(1)
        if name in ("buona", "link"):
            check(wait(lambda: said(f"versione {expect_version} confermata"), 75), "nessuna conferma")
            check(sha(exe) == sha(BUILDS / "buona.exe"), "programma non aggiornato")
            check(not pending.exists(), "aggiornamento rimasto in sospeso")
            for f in ("settings.toml", "rules.json"):
                check(any((data / "backup").glob(f"aggiornamento-*/{f}")), f"manca la copia di {f}")
            time.sleep(2)
            check(len(processes(app)) == 1, f"processi: {len(processes(app))}")
            if name == "link":
                session = json.loads((data / "session.json").read_text(encoding="utf-8"))
                tabs = [t for ws in session["ws"].values() for t in ws["tabs"]]
                opened = sum(t["url"] == "https://example.org/aperto" for t in tabs)
                check(opened == 4, f"link aperti: {opened}")
        elif name in ("firma", "manomesso"):
            # la vecchia versione controlla dopo 4 s: si aspetta l'esito nel log del browser
            logs = lambda: "".join(p.read_text(encoding="utf-8", errors="replace") for p in (data / "logs").glob("chrust*"))
            word = "firma dell'aggiornamento non valida" if name == "firma" else "SHA-256 fallita"
            check(wait(lambda: word in logs(), 45), "rifiuto non registrato")
            check(sha(exe) == old, "programma cambiato")
            check(not list(app.glob("Chrust.exe.*")), "file dell'aggiornamento rimasti")
            check(len(processes(app)) == 1, "la vecchia versione non e' rimasta aperta")
        else:
            check(wait(lambda: said(f"ripristinata la versione {OLD}"), 75), "nessun ripristino")
            check(wait(lambda: processes(app), 10), "Chrust non e' ripartito")
            time.sleep(12)  # il nuovo controllo non deve riproporre la versione difettosa
            check(sha(exe) == old, "programma non ripristinato")
            check(len(processes(app)) == 1, f"processi: {len(processes(app))}")
            check(not pending.exists(), "aggiornamento rimasto in sospeso")
            check('home_greeting = "ciao"' in (data / "settings.toml").read_text(encoding="utf-8"), "impostazioni perse")
            tabs = json.loads((data / "session.json").read_text(encoding="utf-8"))["ws"]["personale"]["tabs"]
            check([t["title"] for t in tabs] == ["Prima", "Seconda"], f"schede: {tabs}")
            version = VERSIONS["finestra" if name == "spento" else name][0]
            check(version in (data / "update" / "versioni-difettose.txt").read_text(), "versione non segnata")
            check(log.read_text(encoding="utf-8").count("scambio eseguito") == 1, "aggiornamento ripetuto")
    finally:
        for pid in processes(app):
            subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True)
        if problems and log.exists():
            problems.append("registro:\n" + log.read_text(encoding="utf-8"))
    return name, problems


def main():
    if WORK.exists() and "--senza-compilare" not in sys.argv:
        shutil.rmtree(WORK)
    for old in [*VERSIONS, "firma", "manomesso", "link", "spento", "release"]:
        shutil.rmtree(WORK / old, ignore_errors=True)
    WORK.mkdir(exist_ok=True)
    if "--senza-compilare" not in sys.argv:
        run(["cargo", "build", "-q", "-p", "release_sign"])
        key, pub = new_key("autore")
        new_key("estraneo")
        build(pub)
    key, stranger = WORK / "autore.key", WORK / "estraneo.key"
    releases = WORK / "release"

    class Handler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *a, **k):
            super().__init__(*a, directory=str(releases), **k)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    port = server.server_address[1]
    jobs = []
    for name, (version, _) in VERSIONS.items():
        jobs.append((name, publish(releases, port, name, BUILDS / f"{name}.exe", version, key), version))
    good = BUILDS / "buona.exe"
    jobs.append(("link", publish(releases, port, "link", good, "2.0.0", key), "2.0.0"))
    jobs.append(("spento", publish(releases, port, "spento", BUILDS / "finestra.exe", "2.0.2", key), "2.0.2"))
    jobs.append(("firma", publish(releases, port, "firma", good, "2.0.0", stranger), None))
    jobs.append(("manomesso", publish(releases, port, "manomesso", good, "2.0.0", key, tamper=True), None))
    with concurrent.futures.ThreadPoolExecutor(len(jobs)) as pool:
        results = list(pool.map(lambda j: scenario(*j), jobs))
    for name, problems in results:
        print(f"{'OK ' if not problems else 'NO '} {name}" + "".join(f"\n     {p}" for p in problems))
    sys.exit(any(p for _, p in results))


if __name__ == "__main__":
    main()
