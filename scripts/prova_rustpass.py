"""Prova Chrust insieme al canale vero di RustPass, con un vault finto e credenziali finte.

Compila le prove di RustPass in una cartella a parte (il programma in uso non si tocca), avvia il
servizio di prova e lancia il gruppo "rustpass" di Chrust su un desktop non visibile.

Uso:  python scripts/prova_rustpass.py <Chrust.exe> <resoconto.json> [cartella di RustPass]
"""

import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    exe, report = (str(pathlib.Path(a).resolve()) for a in sys.argv[1:3])
    source = pathlib.Path(sys.argv[3] if len(sys.argv) > 3 else r"C:\Projects\RustPass").resolve()
    env = {**os.environ, "CARGO_TARGET_DIR": str(source / "target" / "req2" / "build")}
    built = subprocess.run(
        ["cargo", "test", "-p", "rustpass", "--bin", "rustpass", "--no-run", "--message-format=json"],
        cwd=source, env=env, stdout=subprocess.PIPE, text=True, encoding="utf-8", check=True,
    )
    found = [json.loads(line) for line in built.stdout.splitlines() if line.startswith("{")]
    service = next(m["executable"] for m in found if m.get("executable"))
    with tempfile.TemporaryDirectory(prefix="chrust-rustpass-") as folder:
        name = pathlib.Path(folder) / "canale.txt"
        server = subprocess.Popen(
            [service, "--ignored", "--exact", "ipc::tests::servizio_di_prova_per_chrust"],
            cwd=source / "crates" / "app", env={**env, "RUSTPASS_PROVA": str(name)},
            stdout=subprocess.DEVNULL,
        )
        try:
            end = time.time() + 20
            while not (name.exists() and name.read_text()):
                if server.poll() is not None or time.time() > end:
                    sys.exit("il servizio di prova di RustPass non parte")
                time.sleep(0.1)
            subprocess.run(
                [sys.executable, str(HERE / "desktop_nascosto.py"), "--limite", "240", exe,
                 "--selftest", "--portable", "--phase", "7", "--group", "rustpass",
                 "--report", report],
                env={**os.environ, "CHRUST_TEST_RUSTPASS": name.read_text()},
                cwd=HERE.parent,
            )
        finally:
            name.unlink(missing_ok=True)
            server.wait(10)
    checks = json.loads(pathlib.Path(report).read_text(encoding="utf-8"))["checks"]
    bad = [c for c in checks if not c["ok"]]
    print(f"rustpass: {len(checks) - len(bad)}/{len(checks)}")
    for c in bad:
        print("  NO", c["name"], c["detail"])
    sys.exit(1 if bad else 0)


main()
