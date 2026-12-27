"""Compila gli eseguibili da firmare: Chrust.exe e rustpass.exe, senza dati personali.

I compilatori scrivono negli eseguibili i percorsi dei sorgenti, e quelli delle librerie stanno nella
cartella di chi compila. Qui i percorsi si sostituiscono (le cartelle si leggono dall'ambiente, non
stanno in nessun file) e poi si controlla il risultato: se resta un nome, ci si ferma.

Uso:  python scripts/prepara_release.py <cartella dei sorgenti di RustPass>
Esce: dist/da-firmare-<versione>/  con Chrust.exe, rustpass.exe, LICENZE.txt e chrust-firma.exe
"""

import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent.parent
TARGET = HERE / "target" / "pubblica"
# Le librerie in C (crittografia, SQLite) scrivono il percorso dei loro sorgenti e nessuna opzione lo
# toglie da tutte: si compilano da qui, fuori dalla cartella personale.
CRATES = TARGET / "cargo"
# senza questo, su un PC pulito mancherebbe la libreria di Visual C++
BASE = ["-C", "target-feature=+crt-static"]
LICENCE = re.compile(r"^(licen[sc]e|copying|notice|unlicense|ofl)([-_.].*)?$", re.I)


def folder(variable, default):
    return pathlib.Path(os.environ.get(variable) or pathlib.Path.home() / default)


def environment(source, name):
    # l'ultima sostituzione che vale vince: dalla cartella piu' generale alla piu' precisa
    places = [
        (pathlib.Path.home(), "casa"),
        (folder("RUSTUP_HOME", ".rustup"), "rustup"),
        (folder("CARGO_HOME", ".cargo"), "cargo"),
        (CRATES, "cargo"),
        (source, name),
    ]
    flags = BASE + [f"--remap-path-prefix={path}={to}" for path, to in places]
    env = {k: v for k, v in os.environ.items() if k not in ("RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS")}
    return {
        **env,
        "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags),
        "CARGO_TARGET_DIR": str(TARGET / name),
        "CARGO_HOME": str(CRATES),
    }


def own_crates():
    """Copia solo i pacchetti gia' scaricati, per non riscaricarli: mai credenziali o impostazioni."""
    for part in ("cache", "index"):
        old, new = folder("CARGO_HOME", ".cargo") / "registry" / part, CRATES / "registry" / part
        if old.is_dir() and not new.exists():
            shutil.copytree(old, new)


def cargo(source, name, *args):
    subprocess.run(["cargo", *args], cwd=source, env=environment(source, name), check=True)


def packages(source, name, root):
    """Librerie che finiscono davvero nell'eseguibile per Windows."""
    out = subprocess.run(
        ["cargo", "metadata", "--format-version=1", "--locked",
         "--filter-platform", "x86_64-pc-windows-msvc"],
        cwd=source, env=environment(source, name), check=True, stdout=subprocess.PIPE,
    )
    data = json.loads(out.stdout)
    by_id = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    todo = [i for i, p in by_id.items() if p["name"] == root]
    seen = set()
    while todo:
        one = todo.pop()
        if one in seen:
            continue
        seen.add(one)
        for dep in nodes[one]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    return [by_id[i] for i in seen if by_id[i]["source"]]


def licences(sources):
    """Elenco delle librerie e testo delle loro licenze, ogni testo una volta sola."""
    texts, who, lines = {}, {}, []
    for title, source, name, root, extra in sources:
        lines += ["", f"== {title} ==", ""]
        found = sorted(packages(source, name, root), key=lambda p: (p["name"], p["version"]))
        for p in found:
            label = f"{p['name']} {p['version']}"
            lines.append(f"{label}  -  {p['license'] or 'vedi il testo sotto'}")
            base = pathlib.Path(p["manifest_path"]).parent
            files = [f for f in base.iterdir() if f.is_file() and LICENCE.match(f.name)]
            for f in files:
                add(texts, who, f, label)
        for label, f in extra:
            lines.append(label)
            add(texts, who, f, label)
    head = [
        "Chrust e RustPass usano queste librerie di altri autori.",
        "Qui ci sono l'elenco e i testi delle loro licenze.",
    ]
    for key, text in texts.items():
        lines += ["", "-" * 78, "Per: " + ", ".join(sorted(who[key])), "", text]
    return "\n".join(head + lines) + "\n"


def add(texts, who, file, label):
    text = file.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
    key = re.sub(r"\s+", " ", text)
    texts.setdefault(key, text)
    who.setdefault(key, set()).add(label)


def fonts(rustpass):
    """Licenze dei caratteri inclusi in RustPass."""
    base = rustpass / "crates" / "app" / "fonts"
    return [(f"Caratteri: {f.stem}", f) for f in sorted(base.rglob("*")) if LICENCE.match(f.name)]


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    rustpass = pathlib.Path(sys.argv[1]).resolve()
    text = (HERE / "crates" / "app" / "Cargo.toml").read_text(encoding="utf-8")
    version = re.search(r'^version\s*=\s*"([0-9.]+)"', text, re.M).group(1)
    own_crates()
    cargo(HERE, "chrust", "build", "--release", "--locked", "-p", "app", "-p", "release_sign")
    cargo(rustpass, "rustpass", "build", "--release", "--locked", "-p", "rustpass")
    signer = TARGET / "chrust" / "release" / "chrust-firma.exe"
    built = [
        (TARGET / "chrust" / "release" / "Chrust.exe", "Chrust.exe"),
        (TARGET / "rustpass" / "release" / "rustpass.exe", "rustpass.exe"),
    ]
    for exe, _ in built:
        subprocess.run([signer, "controlla", "--exe", exe], check=True)
    out = HERE / "dist" / f"da-firmare-{version}"
    out.mkdir(parents=True, exist_ok=True)
    wanted = {name for _, name in built} | {"LICENZE.txt", "chrust-firma.exe"}
    strange = [f.name for f in out.iterdir() if f.name not in wanted]
    if strange:
        sys.exit(f"In {out} ci sono altri file: {', '.join(strange)}. Toglili e riprova.")
    for exe, name in built:
        shutil.copyfile(exe, out / name)
    shutil.copyfile(signer, out / "chrust-firma.exe")
    listed = licences([
        ("Chrust", HERE, "chrust", "app", []),
        ("RustPass", rustpass, "rustpass", "rustpass", fonts(rustpass)),
    ])
    me = pathlib.Path.home().name.lower()
    if me in listed.lower():
        sys.exit("Le licenze contengono il nome di chi compila")
    (out / "LICENZE.txt").write_text(listed, encoding="utf-8", newline="\n")
    for name in ("Chrust.exe", "rustpass.exe", "LICENZE.txt"):
        data = (out / name).read_bytes()
        print(f"{name}  {len(data)} byte  {hashlib.sha256(data).hexdigest()}")
    print(f"Pronti in {out}")


main()
