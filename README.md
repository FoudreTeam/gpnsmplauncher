# GPN SMP Launcher

Launcher de GPN SMP (Minecraft 1.21.1, NeoForge). Tout le moteur est en Rust (téléchargements,
vérifications, Java, NeoForge, comptes Microsoft, lancement) ; l'interface est une page web légère
affichée par WebView2, déjà présent sur Windows 10/11.

GPN SMP Launcher © 2026 FoudreTeam, Foudremagic. FoudreTeam fournit uniquement le launcher : GPN SMP est un
serveur indépendant, géré par sa propre équipe.

## Développer

À installer une seule fois : Rust (`winget install Rustlang.Rustup`) et les Build Tools C++ de Visual Studio.

```powershell
cd src-tauri
cargo test           # tests du moteur
cargo run            # lance le launcher (mode développement)
```

Pour fabriquer l'installeur sur son PC :

```powershell
cargo install tauri-cli --version "^2" --locked
cargo tauri build --bundles nsis
```

L'installeur est créé dans `src-tauri\target\release\bundle\nsis`.

| Variable | Effet |
|---|---|
| `GPNSMP_LAUNCHER_DIR=E:\test\launcher` | Utilise un autre dossier de réglages et de comptes, pour tester sans toucher à sa vraie installation. |
| `GPNSMP_AUTOLAUNCH=1` | Lance le jeu tout seul au démarrage (build de développement uniquement). |
| `GPNSMP_LOG=debug` | Journaux plus détaillés. |

## Fichiers à héberger

Le launcher lit `https://dl.foudremagic.fr/gpn/distribution-gpnsmp.json`. Sur l'hébergement :

```
gpn/
  distribution-gpnsmp.json
  mods/            les jars, avec exactement le même nom que sur le PC
```

Rien d'autre à héberger : Minecraft, Java et NeoForge viennent de leurs sites officiels.

### Changer les mods

1. Mettre les jars voulus dans un dossier (uniquement les mods du serveur).
2. Vérifier `outils/serveur.json` (adresse du serveur, version de NeoForge), et augmenter `version`.
3. Lancer :

   ```powershell
   python outils\creer-distribution.py "C:\chemin\vers\mods"
   ```

4. Envoyer les jars dans `gpn/mods/` **puis** le nouveau `distribution-gpnsmp.json`.

L'outil prend exactement les jars du dossier, sans rien ajouter ni mettre à jour, et prévient
s'il manque une dépendance obligatoire.

## Publier une version du launcher

0. Une seule fois : copier `ci/launcher.yml` dans `.github/workflows/`.
1. Monter la version dans `src-tauri/Cargo.toml` **et** `src-tauri/tauri.conf.json` (identiques).
2. Pousser sur GitHub, puis onglet **Actions → Launcher → Run workflow**.
3. Une release en **brouillon** est créée (Windows, Linux, macOS et les fichiers `latest*.yml`).
   La publier : tous les launchers installés se mettent à jour.

Le dépôt doit être public pour que les joueurs puissent télécharger les mises à jour.

## Organisation

```
src-tauri/src/
  lib.rs        commandes appelées par l'interface
  launch.rs     parcours « Jouer » : compte → fichiers → Java → NeoForge → mods → lancement
  loader.rs     installation de NeoForge à partir de son installeur officiel
  distro.rs     lecture de distribution-gpnsmp.json
  mojang.rs     fichiers de Minecraft (version, bibliothèques, ressources)
  download.rs   vérification et téléchargements parallèles avec reprise
  mods.rs       dossier mods : uniquement les mods de la distribution
  userfiles.rs  fichiers que le joueur peut modifier (configurations)
  java.rs       Java 21 fourni par le launcher (Temurin)
  auth.rs       comptes Microsoft
  config.rs     réglages
  updater.rs    mise à jour du launcher
  reinstall.rs  réinstallation propre
  status.rs     joueurs connectés et ping
  news.rs       annonces RSS
ui/             interface (HTML/CSS/JS, sans étape de compilation)
outils/         création de distribution-gpnsmp.json
```

## macOS

- Le DMG est universel (Intel et Apple Silicon).
- L'application n'est pas signée par un compte développeur Apple : au premier lancement, clic droit
  sur l'application → **Ouvrir** (ou Réglages Système → Confidentialité et sécurité → « Ouvrir quand même »).
- Mises à jour : le launcher télécharge le nouveau DMG et l'ouvre ; il suffit de glisser
  l'application dans Applications.
