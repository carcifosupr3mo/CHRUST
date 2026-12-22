"""Riavvio vero di un progetto: il primo avvio lo crea e lo chiude, il secondo lo riapre.

Uso: python scripts/prova_progetti.py <Chrust.exe> [avviatore...]
L'avviatore facoltativo precede il comando (per esempio uno script che nasconde le finestre).
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile

exe = os.path.abspath(sys.argv[1])
launcher = sys.argv[2:]
root = tempfile.mkdtemp(prefix="Chrust-selftest-progetti-")
ok = True
try:
    for name in ("primo avvio", "dopo il riavvio"):
        report = os.path.join(root, "rapporto.json")
        env = {**os.environ, "CHRUST_SELFTEST_DIR": root}
        cmd = [*launcher, exe, "--selftest", "--portable", "--phase", "7", "--group", "progetti", "--report", report]
        code = subprocess.run(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=200).returncode
        checks = json.load(open(report, encoding="utf-8"))["checks"]
        bad = [c for c in checks if not c["ok"]]
        print(f"{name}: {len(checks) - len(bad)}/{len(checks)}")
        for c in bad:
            print("  NO", c["name"], c["detail"])
        ok = ok and code == 0 and not bad
        if name != "primo avvio":
            ok = ok and any(c["name"] == "progetto_dopo_il_riavvio" for c in checks)
finally:
    shutil.rmtree(root, ignore_errors=True)
print("PROVA SUPERATA" if ok else "PROVA FALLITA")
sys.exit(0 if ok else 1)
