"""Prova delle estensioni con un vero riavvio, in un profilo temporaneo.

1. l'estensione "Sonda" prova una per una le API e le confronta con l'elenco pubblicato;
2. se si indica una cartella con estensioni vere scompattate (una sottocartella ciascuna:
   Dark Reader, uBlock Origin Lite, Vimium), le installa, chiude Chrust, lo riapre sullo stesso
   profilo e controlla che funzionino dalla prima pagina;
3. simula tre avvii interrotti: la modalita' sicura deve fermare estensioni, script e regole.

Uso:  python scripts/prova_estensioni.py <Chrust.exe> [cartella con le estensioni]
"""

import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
SCRIPT = """// ==UserScript==
// @name prova
// @match *://*/*
// ==/UserScript==
document.documentElement.setAttribute('data-prova', '1');
"""
RULE = {
    "id": "muta", "name": "Silenzia tutto", "enabled": True,
    "when": {"tipo": "site", "domains": []}, "then": [{"tipo": "mute"}],
}


def group(exe, name, env):
    report = pathlib.Path(tempfile.mkdtemp(prefix="chrust-estensioni-")) / "esito.json"
    subprocess.run(
        [exe, "--selftest", "--portable", "--phase", "7", "--group", name, "--report", str(report)],
        env={**os.environ, **env},
        timeout=300,
    )
    data = json.loads(report.read_text(encoding="utf-8"))
    shutil.rmtree(report.parent, ignore_errors=True)
    bad = [c for c in data["checks"] if not c["ok"]]
    print(f"{name}: {len(data['checks']) - len(bad)}/{len(data['checks'])}")
    for c in bad:
        print("  NO", c["name"], c["detail"])
    return not bad


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    exe = str(pathlib.Path(sys.argv[1]).resolve())
    ok = group(exe, "estensioni", {})
    if len(sys.argv) > 2:
        profile = pathlib.Path(tempfile.gettempdir()) / f"Chrust-selftest-estensioni-{os.getpid()}"
        env = {
            "CHRUST_SELFTEST_DIR": str(profile),
            "CHRUST_TEST_EXTENSIONS": str(pathlib.Path(sys.argv[2]).resolve()),
        }
        for when in ("installazione", "dopo il riavvio"):
            print(when, end=" - ")
            ok &= group(exe, "estensioni_vere", env)
        # tre avvii interrotti: modalita' sicura, senza estensioni, script e regole
        (profile / "avvio.txt").write_text("3")
        (profile / "userscripts" / "prova.user.js").write_text(SCRIPT)
        (profile / "rules.json").write_text(json.dumps([RULE]))
        print("dopo tre avvii interrotti", end=" - ")
        ok &= group(exe, "sicura", env)
        shutil.rmtree(profile, ignore_errors=True)
    sys.exit(0 if ok else 1)


main()
