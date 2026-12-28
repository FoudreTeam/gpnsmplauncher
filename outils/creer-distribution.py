#!/usr/bin/env python3
"""Crée distribution-gpnsmp.json pour le GPN SMP Launcher.

    python creer-distribution.py "C:\\chemin\\du\\modpack\\mods"
    python creer-distribution.py mods --fichiers fichiers

Le script ne télécharge, n'ajoute et ne met à jour aucun mod : la distribution contient exactement
les .jar du dossier donné. Les informations du serveur se règlent dans serveur.json.

À envoyer ensuite sur le serveur de téléchargement :
    gpn/distribution-gpnsmp.json     le fichier créé
    gpn/mods/                 les .jar, sans changer leur nom
    gpn/files/                le contenu du dossier « --fichiers » (configs, options.txt…), si utilisé

Mods optionnels, dans serveur.json : { "nom-du-fichier.jar": true } (true = activé par défaut).
"""
import argparse
import hashlib
import io
import json
import re
import sys
import zipfile
from pathlib import Path
from urllib.parse import quote

try:
    import tomllib
except ImportError:  # Python < 3.11 : pas de contrôle des dépendances
    tomllib = None

HERE = Path(__file__).resolve().parent


def md5(path):
    h = hashlib.md5()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def read_mod(data):
    """Mods déclarés, dépendances obligatoires et jars embarqués d'un .jar NeoForge."""
    mods, needs = [], []
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        names = z.namelist()
        manifest = z.read("META-INF/MANIFEST.MF").decode("utf-8", "replace") if "META-INF/MANIFEST.MF" in names else ""
        jar_version = re.search(r"^Implementation-Version:\s*(.+?)\s*$", manifest, re.M)
        if tomllib and "META-INF/neoforge.mods.toml" in names:
            info = tomllib.loads(z.read("META-INF/neoforge.mods.toml").decode("utf-8", "replace"))
            for m in info.get("mods", []):
                version = str(m.get("version", ""))
                if "${" in version:
                    version = jar_version.group(1) if jar_version else ""
                mods.append((m["modId"], m.get("displayName") or m["modId"], version))
            for owner, deps in info.get("dependencies", {}).items():
                for d in deps:
                    if (d.get("type") or "required").lower() == "required" and str(d.get("side", "BOTH")).upper() != "SERVER":
                        needs.append((owner, d["modId"], d.get("versionRange", "")))
        for n in names:
            if n.startswith("META-INF/jarjar/") and n.endswith(".jar"):
                sub_mods, sub_needs = read_mod(z.read(n))
                mods += [(i, "", v) for i, _, v in sub_mods]
                needs += sub_needs
    return mods, needs


def artifact(path, url):
    return {"size": path.stat().st_size, "MD5": md5(path), "url": url}


def main():
    ap = argparse.ArgumentParser(description="Crée distribution-gpnsmp.json pour le GPN SMP Launcher.")
    ap.add_argument("mods", type=Path, help="dossier qui contient les .jar")
    ap.add_argument("--fichiers", type=Path, help="autres fichiers à installer dans le dossier du jeu (config, options.txt…)")
    ap.add_argument("--serveur", type=Path, default=HERE / "serveur.json")
    ap.add_argument("--sortie", type=Path, default=HERE / "distribution-gpnsmp.json")
    a = ap.parse_args()

    conf = json.loads(a.serveur.read_text("utf-8"))
    base = conf["adresseFichiers"].rstrip("/")
    optional = conf.get("modsOptionnels", {})
    jars = sorted((p for p in a.mods.iterdir() if p.suffix.lower() == ".jar"), key=lambda p: p.name.lower())
    if not jars:
        sys.exit(f"Aucun .jar dans {a.mods}")

    modules, present, needs, owners = [], {"minecraft", "neoforge"}, [], {}
    for jar in jars:
        try:
            mods, deps = read_mod(jar.read_bytes())
        except (zipfile.BadZipFile, ValueError, KeyError) as e:
            print(f"  ! {jar.name} : informations illisibles ({e})")
            mods, deps = [], []
        present |= {m[0] for m in mods}
        owners.update({m[0]: jar.name for m in mods})
        needs += deps
        main_mod = next((m for m in mods if m[1]), None)
        module = {
            "id": main_mod[0] if main_mod else jar.stem,
            "name": main_mod[1] if main_mod else jar.stem,
            "type": "NeoForgeMod",
        }
        if jar.name in optional:
            module["required"] = {"value": False, "def": bool(optional[jar.name])}
        module["artifact"] = artifact(jar, f"{base}/mods/{quote(jar.name)}")
        modules.append(module)
        print(f"  + {module['name']} {main_mod[2] if main_mod else ''} ({jar.name})")

    if a.fichiers:
        for p in sorted(x for x in a.fichiers.rglob("*") if x.is_file()):
            rel = p.relative_to(a.fichiers).as_posix()
            # Le joueur peut changer ces fichiers : ils ne sont remplacés que si vous en publiez une nouvelle version.
            module = {"id": rel, "name": p.name, "type": "File", "keepUserChanges": True}
            module["artifact"] = {**artifact(p, f"{base}/files/{quote(rel)}"), "path": rel}
            modules.append(module)
            print(f"  + fichier {rel}")

    for name in optional:
        if name not in {j.name for j in jars}:
            print(f"  ! mod optionnel absent du dossier : {name}")

    server = {k: conf[k] for k in ("id", "name", "description", "version", "address", "minecraftVersion")}
    server |= {
        "loader": {"type": "neoforge", "version": conf["neoforge"]},
        "mainServer": True,
        "autoconnect": bool(conf.get("autoconnect")),
        "modules": modules,
    }
    distro = {"version": "1.0.0", **({"rss": conf["rss"]} if conf.get("rss") else {}), "servers": [server]}
    a.sortie.write_text(json.dumps(distro, ensure_ascii=False, indent=2) + "\n", "utf-8")
    print(f"\n{len(jars)} mods, NeoForge {conf['neoforge']} : {a.sortie}")

    if not conf["address"]:
        print("ATTENTION : l'adresse du serveur est vide dans serveur.json (état du serveur et connexion automatique inactifs).")
    missing = sorted({(dep, rng, owner) for owner, dep, rng in needs if dep not in present})
    for dep, rng, owner in missing:
        print(f"ATTENTION : {owner} ({owners.get(owner, '?')}) a besoin du mod « {dep} » {rng}, absent du dossier : le jeu ne démarrera pas.")
    if not tomllib:
        print("(Python 3.11 ou plus récent est nécessaire pour contrôler les dépendances des mods.)")


if __name__ == "__main__":
    main()
