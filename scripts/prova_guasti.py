"""Rovina apposta ogni file di un profilo di prova e controlla che Chrust parta e lo spieghi.

Uso: python scripts/prova_guasti.py <Chrust.exe> [avviatore...]
L'avviatore facoltativo precede il comando (per esempio uno script che nasconde le finestre).
Ogni guasto parte da una copia dello stesso profilo sano; tre alla volta.
"""

import concurrent.futures
import json
import os
import shutil
import subprocess
import sys
import tempfile

exe = os.path.abspath(sys.argv[1])
launcher = sys.argv[2:]
top = tempfile.mkdtemp(prefix="chrust-guasti-")


def run(root, broken):
    report = os.path.join(root, "rapporto.json")
    if os.path.exists(report):
        os.remove(report)
    env = {**os.environ, "CHRUST_SELFTEST_DIR": root, "CHRUST_GUASTO": broken}
    cmd = [*launcher, exe, "--selftest", "--portable", "--phase", "7", "--group", "guasti", "--report", report]
    code = subprocess.run(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=200).returncode
    try:
        checks = json.load(open(report, encoding="utf-8"))["checks"]
    except OSError:
        return code, 0, ["non e' partito"]
    bad = [f"{c['name']} {c['detail']}" for c in checks if not c["ok"]]
    return code, len(checks), bad


def damage(path, how):
    data = open(path, "rb").read() if os.path.exists(path) else b""
    if how == "vuoto":
        data = b""
    elif how == "troncato":
        # a meta' di una riga: tagliato a fine riga un file di testo resterebbe valido
        data = data[: max(1, len(data) // 2)].rstrip()
        data = data[: max(1, len(data) - 3)]
    elif how == "a caso":
        data = bytes((i * 37 + 11) % 256 for i in range(max(64, len(data))))
    elif how == "in mezzo":
        m = len(data) // 2
        data = data[:m] + b"\xaa" * 9000 + data[m + 9000 :]
    open(path, "wb").write(data)


CASES = [("settings.toml", "a caso"), ("settings.toml", "troncato"), ("theme.toml", "a caso"),
         ("session.json", "troncato"), ("rules.json", "a caso"), ("extensions.json", "troncato"),
         ("apps.json", "a caso"), ("sites.json", "troncato"), ("sync_state.json", "a caso"),
         ("procedure.bin", "a caso"), ("siti.bin", "troncato"), ("vault.key", "a caso"),
         ("sync.key", "a caso"), ("vault.bin", "a caso"), ("vault.bin", "vuoto"),
         ("Chrust.db", "a caso"), ("Chrust.db", "in mezzo"), ("Chrust.db", "troncato"),
         ("memoria.db", "a caso"), ("avvio.txt", "a caso")]


def case(n, file, how):
    root = os.path.join(top, f"Chrust-selftest-guasto-{n}")
    # senza la cache del motore: e' grande e non riguarda questi file
    shutil.copytree(sano, root, ignore=shutil.ignore_patterns("profiles", "logs"))
    if file == "Chrust.db":
        for s in ("-wal", "-shm"):
            if os.path.exists(os.path.join(root, file + s)):
                os.remove(os.path.join(root, file + s))
    damage(os.path.join(root, file), how)
    # come dopo un'interruzione: il database si controlla a fondo
    if file == "Chrust.db":
        open(os.path.join(root, "avvio.txt"), "w").write("1")
    code, n_checks, bad = run(root, file)
    shutil.rmtree(root, ignore_errors=True)
    return file, how, code, n_checks, bad


ok = True
try:
    sano = os.path.join(top, "Chrust-selftest-sano")
    os.makedirs(sano)
    code, n, bad = run(sano, "")
    print(f"profilo sano: {n - len(bad)}/{n}", *bad)
    ok = code == 0
    if ok:
        with concurrent.futures.ThreadPoolExecutor(3) as pool:
            jobs = [pool.submit(case, i, *c) for i, c in enumerate(CASES)]
            for j in jobs:
                file, how, code, n, bad = j.result()
                good = code == 0 and not bad
                ok = ok and good
                print(f"{'OK' if good else 'NO'} {file} {how}: {n - len(bad)}/{n}", *bad, flush=True)
finally:
    shutil.rmtree(top, ignore_errors=True)
print("PROVA SUPERATA" if ok else "PROVA FALLITA")
sys.exit(0 if ok else 1)
