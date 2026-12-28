//! Installation de NeoForge, comme le fait son installeur officiel.
//!
//! NeoForge ne distribue pas le jeu modifié (il contient du code de Minecraft) : son installeur
//! fournit une liste de petits outils Java (« processeurs ») qui le fabriquent sur la machine du
//! joueur à partir du jeu d'origine. Le launcher télécharge l'installeur officiel, lit
//! `install_profile.json` et `version.json`, exécute ces outils une seule fois, puis garde les
//! empreintes des fichiers produits pour vérifier à chaque lancement qu'ils sont intacts.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio_util::sync::CancellationToken;

use crate::distro::Loader;
use crate::download::{self, DlItem, FileIndex, Hash};
use crate::error::{AppError, AppResult};
use crate::maven::{self, MavenId};
use crate::paths::{self, GamePaths};

const NEOFORGE_MAVEN: &str = "https://maven.neoforged.net/releases/net/neoforged/neoforge";

/// Trace d'une installation réussie : versions/<id>/installation.json.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Marker {
    installer_sha1: String,
    /// Fichiers fabriqués : chemin relatif aux bibliothèques, taille, SHA-1.
    outputs: Vec<Output>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Output {
    path: String,
    size: u64,
    sha1: String,
}

/// Ce qu'il faut pour lancer le jeu avec NeoForge.
pub struct Prepared {
    /// version.json de NeoForge (classe principale, arguments).
    pub version_json: Value,
    /// Fichiers à vérifier / télécharger.
    pub downloads: Vec<DlItem>,
    /// Bibliothèques pour le classpath : clé sans version → chemin.
    pub classpath_libs: Vec<(String, PathBuf)>,
    /// Fabrication à faire après les téléchargements (None : déjà faite).
    pub install: Option<Install>,
}

/// Fabrication du jeu modifié.
pub struct Install {
    profile: Value,
    installer: PathBuf,
    installer_sha1: String,
    marker: PathBuf,
    minecraft: String,
    has_mojmaps: bool,
}

fn title() -> String {
    tr!("Installation de NeoForge", "Installing NeoForge")
}

fn bad_installer(detail: impl std::fmt::Display) -> AppError {
    AppError::new(
        "loader-install",
        title(),
        tr!("L'installeur de NeoForge est illisible ou inattendu ({detail}).", "The NeoForge installer is unreadable or unexpected ({detail})."),
    )
}

/// Lit un fichier de l'installeur (le « / » du début est facultatif).
fn read_entry(installer: &Path, name: &str) -> AppResult<Vec<u8>> {
    let file = std::fs::File::open(installer).map_err(|e| AppError::io(title(), e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(bad_installer)?;
    let mut entry = zip.by_name(name.trim_start_matches('/')).map_err(|e| bad_installer(format!("{name} : {e}")))?;
    let mut out = Vec::new();
    entry.read_to_end(&mut out).map_err(|e| AppError::io(title(), e))?;
    Ok(out)
}

fn read_json(installer: &Path, name: &str) -> AppResult<Value> {
    serde_json::from_slice(&read_entry(installer, name)?).map_err(bad_installer)
}

/// Chemin d'un artefact Maven dans le dossier des bibliothèques.
fn artifact_path(libraries: &Path, id: &str) -> AppResult<PathBuf> {
    MavenId::parse(id)
        .and_then(|m| paths::safe_join(libraries, &m.path()))
        .ok_or_else(|| bad_installer(id))
}

/// Télécharge l'installeur officiel (ou réutilise la copie locale intacte).
async fn fetch_installer(
    client: &reqwest::Client,
    gp: &GamePaths,
    loader: &Loader,
    index: &Arc<FileIndex>,
    cancel: &CancellationToken,
) -> AppResult<(PathBuf, String)> {
    let v = &loader.version;
    let path = paths::safe_join(&gp.common.join("installers"), &format!("neoforge-{v}-installer.jar")).ok_or_else(|| bad_installer(v))?;
    let sha_path = path.with_extension("jar.sha1");
    if let Ok(known) = std::fs::read_to_string(&sha_path) {
        let known = known.trim().to_string();
        let item = DlItem { url: String::new(), path: path.clone(), size: None, hash: Some(Hash::Sha1(known.clone())), kind: "loader" };
        if known.len() == 40 && download::is_valid(&item, index, false) {
            return Ok((path, known));
        }
    }
    let url = loader.url.clone().filter(|u| !u.is_empty()).unwrap_or_else(|| format!("{NEOFORGE_MAVEN}/{v}/neoforge-{v}-installer.jar"));
    let context = || tr!("Impossible de joindre le site de NeoForge", "Couldn't reach the NeoForge website");
    let mut sha1 = String::new();
    let mut last = String::new();
    for attempt in 0..4u64 {
        if cancel.is_cancelled() {
            return Err(AppError::cancelled());
        }
        match client.get(format!("{url}.sha1")).timeout(Duration::from_secs(20)).send().await {
            Ok(r) if r.status().is_success() => {
                let text = r.text().await.unwrap_or_default();
                let h = text.split_whitespace().next().unwrap_or("").to_lowercase();
                if h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit()) {
                    sha1 = h;
                    break;
                }
                last = tr!("réponse invalide", "invalid response");
            }
            Ok(r) if r.status().as_u16() == 404 => {
                return Err(AppError::new(
                    "loader-install",
                    title(),
                    tr!(
                        "NeoForge {v} n'existe pas chez NeoForge. Prévenez l'équipe GPN SMP.",
                        "NeoForge {v} doesn't exist on the NeoForge website. Let the GPN SMP team know."
                    ),
                ))
            }
            Ok(r) => last = format!("HTTP {}", r.status()),
            Err(e) => last = e.to_string(),
        }
        tokio::time::sleep(Duration::from_millis(600 * (attempt + 1))).await;
    }
    if sha1.is_empty() {
        return Err(AppError::network(context(), last));
    }
    let item = DlItem { url, path: path.clone(), size: None, hash: Some(Hash::Sha1(sha1.clone())), kind: "loader" };
    let todo = download::verify(vec![item], index.clone(), false, cancel, |_, _| {}).await?;
    download::download_all(client, todo, index.clone(), cancel, Arc::new(|_| {})).await?;
    let _ = std::fs::write(&sha_path, &sha1);
    Ok((path, sha1))
}

/// Bibliothèques d'un profil au format Mojang. Celles sans adresse sont dans l'installeur (maven/…).
fn libraries(list: Option<&Value>, gp: &GamePaths, installer: &Path) -> AppResult<Vec<(String, DlItem)>> {
    let mut out = Vec::new();
    for lib in list.and_then(Value::as_array).into_iter().flatten() {
        let name = lib.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
        let art = lib.pointer("/downloads/artifact").ok_or_else(|| bad_installer(&name))?;
        let s = |k: &str| art.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let rel = s("path");
        let path = paths::safe_join(&gp.libraries, &rel).ok_or_else(|| bad_installer(&name))?;
        let hash = Some(s("sha1")).filter(|h| h.len() == 40).map(Hash::Sha1);
        let url = s("url");
        if url.is_empty() {
            let bytes = read_entry(installer, &format!("maven/{rel}"))?;
            if std::fs::metadata(&path).map(|m| m.len() != bytes.len() as u64).unwrap_or(true) {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| AppError::io(title(), e))?;
                }
                std::fs::write(&path, &bytes).map_err(|e| AppError::io(title(), e))?;
            }
        }
        out.push((name, DlItem { url, path, size: art.get("size").and_then(Value::as_u64), hash, kind: "library" }));
    }
    Ok(out)
}

/// Les fichiers fabriqués sont-ils tous là et intacts ?
fn is_installed(marker: &Path, installer_sha1: &str, gp: &GamePaths, index: &FileIndex) -> bool {
    let Some(m) = std::fs::read(marker).ok().and_then(|b| serde_json::from_slice::<Marker>(&b).ok()) else { return false };
    m.installer_sha1 == installer_sha1
        && !m.outputs.is_empty()
        && m.outputs.iter().all(|o| {
            paths::safe_join(&gp.libraries, &o.path).is_some_and(|path| {
                let item = DlItem { url: String::new(), path, size: Some(o.size), hash: Some(Hash::Sha1(o.sha1.clone())), kind: "loader" };
                download::is_valid(&item, index, false)
            })
        })
}

/// Prépare NeoForge : lit l'installeur et dresse la liste des fichiers nécessaires.
pub async fn prepare(
    client: &reqwest::Client,
    gp: &GamePaths,
    loader: &Loader,
    minecraft: &str,
    vanilla: &Value,
    index: &Arc<FileIndex>,
    cancel: &CancellationToken,
) -> AppResult<Prepared> {
    if loader.kind != "neoforge" {
        return Err(AppError::other(
            tr!("Distribution invalide", "Invalid distribution"),
            tr!("Chargeur de mods inconnu : {}", "Unknown mod loader: {}", loader.kind),
        ));
    }
    let (installer, installer_sha1) = fetch_installer(client, gp, loader, index, cancel).await?;
    let profile = read_json(&installer, "install_profile.json")?;
    let version_json = read_json(&installer, profile.get("json").and_then(Value::as_str).unwrap_or("/version.json"))?;
    let wanted = profile.get("minecraft").and_then(Value::as_str).unwrap_or_default();
    if wanted != minecraft {
        return Err(AppError::other(
            tr!("Distribution invalide", "Invalid distribution"),
            tr!(
                "NeoForge {} est fait pour Minecraft {wanted}, mais le serveur est en {minecraft}.",
                "NeoForge {} is made for Minecraft {wanted}, but the server runs {minecraft}.",
                loader.version
            ),
        ));
    }

    let mut downloads = Vec::new();
    let mut classpath_libs = Vec::new();
    for (name, item) in libraries(version_json.get("libraries"), gp, &installer)? {
        classpath_libs.push((maven::mojang_versionless(name.split('@').next().unwrap_or(&name)), item.path.clone()));
        downloads.push(item);
    }

    let id = version_json.get("id").and_then(Value::as_str).unwrap_or("neoforge");
    let marker = paths::safe_join(&gp.versions, &format!("{id}/installation.json")).ok_or_else(|| bad_installer(id))?;
    let mut install = None;
    if !is_installed(&marker, &installer_sha1, gp, index) {
        downloads.extend(libraries(profile.get("libraries"), gp, &installer)?.into_iter().map(|(_, i)| i));
        // Noms officiels du code de Minecraft : téléchargés ici plutôt que par l'outil Java, pour
        // profiter des reprises et de la vérification du launcher.
        let mut has_mojmaps = false;
        let target = profile.pointer("/data/MOJMAPS/client").and_then(Value::as_str).and_then(bracketed);
        if let (Some(target), Some(m)) = (target, vanilla.pointer("/downloads/client_mappings")) {
            let url = m.get("url").and_then(Value::as_str).unwrap_or_default();
            if !url.is_empty() {
                downloads.push(DlItem {
                    url: url.into(),
                    path: artifact_path(&gp.libraries, target)?,
                    size: m.get("size").and_then(Value::as_u64),
                    hash: m.get("sha1").and_then(Value::as_str).map(|h| Hash::Sha1(h.into())),
                    kind: "library",
                });
                has_mojmaps = true;
            }
        }
        install = Some(Install { profile, installer, installer_sha1, marker, minecraft: minecraft.into(), has_mojmaps });
    }
    // Les fichiers tirés de l'installeur sont déjà en place.
    downloads.retain(|d| !d.url.is_empty());
    Ok(Prepared { version_json, downloads, classpath_libs, install })
}

fn bracketed(s: &str) -> Option<&str> {
    s.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
}

/// Remplace {CLE} et 'texte' dans un argument (\ protège le caractère suivant), comme l'installeur officiel.
fn replace_tokens(value: &str, data: &HashMap<String, String>) -> AppResult<String> {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next().ok_or_else(|| bad_installer(value))?),
            '{' | '\'' => {
                let end = if c == '{' { '}' } else { '\'' };
                let mut key = String::new();
                loop {
                    match chars.next().ok_or_else(|| bad_installer(value))? {
                        '\\' => key.push(chars.next().ok_or_else(|| bad_installer(value))?),
                        d if d == end => break,
                        d => key.push(d),
                    }
                }
                if c == '{' {
                    out.push_str(data.get(&key).ok_or_else(|| bad_installer(format!("{{{key}}}")))?);
                } else {
                    out.push_str(&key);
                }
            }
            _ => out.push(c),
        }
    }
    Ok(out)
}

/// Classe principale d'un jar (lignes du manifeste coupées à 72 octets comprises).
fn main_class(jar: &Path) -> AppResult<String> {
    let bytes = read_entry(jar, "META-INF/MANIFEST.MF")?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n").replace("\n ", "");
    text.lines()
        .find_map(|l| l.strip_prefix("Main-Class:").map(|v| v.trim().to_string()))
        .filter(|v| !v.is_empty())
        .ok_or_else(|| bad_installer(jar.display()))
}

impl Install {
    fn strings<'a>(v: &'a Value, key: &str) -> Vec<&'a str> {
        v.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect()
    }

    /// Exécute les outils de l'installeur, dans l'ordre. `on_step(fait, total)` suit l'avancement.
    pub async fn run(&self, java: &Path, gp: &GamePaths, cancel: &CancellationToken, on_step: impl Fn(usize, usize)) -> AppResult<()> {
        let temp = gp.common.join("installers").join("temp");
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(&temp).map_err(|e| AppError::io(title(), e))?;
        let result = self.run_in(&temp, java, gp, cancel, on_step).await;
        let _ = std::fs::remove_dir_all(&temp);
        result
    }

    async fn run_in(&self, temp: &Path, java: &Path, gp: &GamePaths, cancel: &CancellationToken, on_step: impl Fn(usize, usize)) -> AppResult<()> {
        let p = |x: &Path| x.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&self.marker);

        // 1. Données : artefacts, textes, ou fichiers à extraire de l'installeur.
        let mut data: HashMap<String, String> = HashMap::new();
        let mut produced: Vec<(String, PathBuf)> = Vec::new();
        for (key, v) in self.profile.get("data").and_then(Value::as_object).into_iter().flatten() {
            let raw = v.get("client").and_then(Value::as_str).unwrap_or_default();
            let value = if let Some(id) = bracketed(raw) {
                let path = artifact_path(&gp.libraries, id)?;
                let rel = MavenId::parse(id).map(|m| m.path()).unwrap_or_default();
                if key != "MOJMAPS" || !self.has_mojmaps {
                    // Reste d'une tentative interrompue.
                    let _ = std::fs::remove_file(&path);
                }
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| AppError::io(title(), e))?;
                }
                produced.push((rel, path.clone()));
                p(&path)
            } else if let Some(text) = raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
                text.to_string()
            } else {
                let to = paths::safe_join(temp, raw).ok_or_else(|| bad_installer(raw))?;
                if let Some(dir) = to.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| AppError::io(title(), e))?;
                }
                std::fs::write(&to, read_entry(&self.installer, raw)?).map_err(|e| AppError::io(title(), e))?;
                p(&to)
            };
            data.insert(key.clone(), value);
        }
        let mc = &self.minecraft;
        data.insert("SIDE".into(), "client".into());
        data.insert("MINECRAFT_JAR".into(), p(&gp.versions.join(mc).join(format!("{mc}.jar"))));
        data.insert("MINECRAFT_VERSION".into(), mc.clone());
        data.insert("ROOT".into(), p(&gp.common));
        data.insert("INSTALLER".into(), p(&self.installer));
        data.insert("LIBRARY_DIR".into(), p(&gp.libraries));

        // 2. Outils prévus pour le client.
        let list: Vec<&Value> = self
            .profile
            .get("processors")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|x| x.get("sides").and_then(Value::as_array).is_none_or(|s| s.iter().any(|v| v == "client")))
            .collect();
        for (i, proc) in list.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(AppError::cancelled());
            }
            on_step(i, list.len());
            let args = Self::strings(proc, "args");
            if self.has_mojmaps && args.contains(&"DOWNLOAD_MOJMAPS") {
                continue;
            }
            let jar_id = proc.get("jar").and_then(Value::as_str).unwrap_or_default();
            let jar = artifact_path(&gp.libraries, jar_id)?;
            let mut cp = vec![p(&jar)];
            for id in Self::strings(proc, "classpath") {
                cp.push(p(&artifact_path(&gp.libraries, id)?));
            }
            let args = args
                .into_iter()
                .map(|a| match bracketed(a) {
                    Some(id) => artifact_path(&gp.libraries, id).map(|x| p(&x)),
                    None => replace_tokens(a, &data),
                })
                .collect::<AppResult<Vec<String>>>()?;
            tracing::info!("NeoForge {}/{} : {jar_id}", i + 1, list.len());
            exec(java, temp, &cp.join(crate::system::classpath_separator()), &main_class(&jar)?, &args, jar_id, cancel).await?;
        }
        on_step(list.len(), list.len());

        // 3. Empreintes des fichiers fabriqués.
        let outputs = tokio::task::spawn_blocking(move || {
            produced
                .into_iter()
                .filter(|(_, path)| path.is_file())
                .map(|(rel, path)| {
                    Ok(Output { path: rel, size: std::fs::metadata(&path)?.len(), sha1: download::hash_file(&path, "sha1")? })
                })
                .collect::<std::io::Result<Vec<_>>>()
        })
        .await
        .map_err(|e| AppError::other(title(), e.to_string()))?
        .map_err(|e| AppError::io(title(), e))?;
        // Le jeu modifié doit exister, sinon rien ne démarrera.
        let patched = self.profile.pointer("/data/PATCHED/client").and_then(Value::as_str).and_then(bracketed).and_then(MavenId::parse);
        if patched.is_some_and(|m| !outputs.iter().any(|o| o.path == m.path() && o.size > 0)) {
            return Err(AppError::new("loader-install", title(), tr!("Le jeu modifié n'a pas été créé.", "The modified game wasn't created.")));
        }
        let marker = Marker { installer_sha1: self.installer_sha1.clone(), outputs };
        if let Some(dir) = self.marker.parent() {
            std::fs::create_dir_all(dir).map_err(|e| AppError::io(title(), e))?;
        }
        std::fs::write(&self.marker, serde_json::to_vec_pretty(&marker).unwrap_or_default()).map_err(|e| AppError::io(title(), e))
    }
}

/// Lit un flux de l'outil : tout va dans le journal, les dernières lignes servent au message d'erreur.
async fn drain(stream: impl AsyncRead + Unpin) -> Vec<String> {
    let mut reader = BufReader::new(stream);
    let mut tail: Vec<String> = Vec::new();
    let mut buf = Vec::new();
    while matches!(reader.read_until(b'\n', &mut buf).await, Ok(n) if n > 0) {
        let line = String::from_utf8_lossy(&buf).trim_end().to_string();
        buf.clear();
        tracing::debug!("  {line}");
        tail.push(line);
        if tail.len() > 12 {
            tail.remove(0);
        }
    }
    tail
}

async fn exec(java: &Path, cwd: &Path, classpath: &str, main: &str, args: &[String], name: &str, cancel: &CancellationToken) -> AppResult<()> {
    let mut cmd = tokio::process::Command::new(java);
    cmd.arg("-Xmx2G").arg("-cp").arg(classpath).arg(main).args(args);
    cmd.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| {
        AppError::new("loader-install", title(), tr!("Java n'a pas pu être lancé ({e}).", "Java couldn't be started ({e})."))
    })?;
    let out = tokio::spawn(drain(child.stdout.take().expect("sortie redirigée")));
    let err = tokio::spawn(drain(child.stderr.take().expect("erreurs redirigées")));
    let status = tokio::select! {
        s = child.wait() => s.map_err(|e| AppError::io(title(), e))?,
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            return Err(AppError::cancelled());
        }
    };
    let (out, err) = (out.await.unwrap_or_default(), err.await.unwrap_or_default());
    if status.success() {
        return Ok(());
    }
    let tail = if err.is_empty() { out } else { err }.join("\n");
    tracing::error!("{name} a échoué ({status})");
    Err(AppError::new(
        "loader-install",
        title(),
        tr!(
            "Un outil de NeoForge a échoué ({name}). Réessayez ; si ça recommence, faites une réinstallation propre.\n\n{tail}",
            "A NeoForge tool failed ({name}). Try again; if it keeps failing, do a clean reinstall.\n\n{tail}"
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn zip_with(path: &Path, files: &[(&str, &[u8])]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn tokens() {
        let data = HashMap::from([("A".to_string(), "C:\\x y".to_string())]);
        assert_eq!(replace_tokens("{A}/run", &data).unwrap(), "C:\\x y/run");
        assert_eq!(replace_tokens("'lit{A}'\\{", &data).unwrap(), "lit{A}{");
        assert!(replace_tokens("{NOPE}", &data).is_err());
        assert!(replace_tokens("{A", &data).is_err());
    }

    #[test]
    fn manifest_main_class() {
        let dir = std::env::temp_dir().join(format!("gpn-manifest-{}", std::process::id()));
        let jar = dir.join("a.jar");
        zip_with(&jar, &[("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\r\nMain-Class: net.neoforged.tools.very.long.packa\r\n ge.Main\r\n\r\n")]);
        assert_eq!(main_class(&jar).unwrap(), "net.neoforged.tools.very.long.package.Main");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Installation complète avec un faux installeur au format de NeoForge 21.1 (demande javac et java).
    #[tokio::test]
    #[ignore = "demande un JDK"]
    async fn installs_with_real_java() {
        let dir = std::env::temp_dir().join(format!("gpn install é {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let gp = GamePaths::new(dir.join("data"));
        // Outil Java minimal : recopie --input dans --output en ajoutant le contenu de --apply.
        let src = dir.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("Helper.java"), "public class Helper { static String tag() { return \"|ok\"; } }").unwrap();
        std::fs::write(src.join("Tool.java"), r#"import java.nio.file.*; public class Tool { public static void main(String[] a) throws Exception {
            String in = null, out = null, apply = null; for (int i = 0; i < a.length - 1; i++) { if (a[i].equals("--input")) in = a[i+1]; if (a[i].equals("--output")) out = a[i+1]; if (a[i].equals("--apply")) apply = a[i+1]; }
            if (in.equals("boom")) throw new IllegalStateException("cassé exprès");
            String s = Files.readString(Path.of(in)); if (apply != null) s += Files.readString(Path.of(apply)); Files.writeString(Path.of(out), s + Helper.tag()); } }"#).unwrap();
        assert!(std::process::Command::new("javac").args(["-encoding", "UTF-8", "Helper.java", "Tool.java"]).current_dir(&src).status().unwrap().success());
        let class = |n: &str| std::fs::read(src.join(n)).unwrap();
        zip_with(&gp.libraries.join("t/tool/1/tool-1-fatjar.jar"), &[("META-INF/MANIFEST.MF", b"Main-Class: Tool\n"), ("Tool.class", &class("Tool.class"))]);
        zip_with(&gp.libraries.join("t/helper/1/helper-1.jar"), &[("Helper.class", &class("Helper.class"))]);
        std::fs::create_dir_all(gp.versions.join("1.21.1")).unwrap();
        std::fs::write(gp.versions.join("1.21.1/1.21.1.jar"), "mc").unwrap();
        let installer = dir.join("installer.jar");
        zip_with(&installer, &[("data/client.lzma", b"+patch")]);
        let profile = |input: &str| serde_json::json!({
            "minecraft": "1.21.1",
            "data": {
                "MOJMAPS": {"client": "[net.minecraft:client:1.21.1-1:mappings@txt]", "server": "x"},
                "BINPATCH": {"client": "/data/client.lzma", "server": "/data/server.lzma"},
                "MC_SRG": {"client": "[net.minecraft:client:1.21.1-1:srg]", "server": "x"},
                "PATCHED": {"client": "[net.neoforged:neoforge:21.1.1:client]", "server": "x"},
                "MCP_VERSION": {"client": "'1.21.1-1'", "server": "x"}
            },
            "processors": [
                {"sides": ["server"], "jar": "t:absent:1", "classpath": [], "args": []},
                {"jar": "t:absent:1", "classpath": [], "args": ["--task", "DOWNLOAD_MOJMAPS"]},
                {"sides": ["client"], "jar": "t:tool:1:fatjar", "classpath": ["t:helper:1"], "args": ["--input", input, "--output", "{MC_SRG}"]},
                {"jar": "t:tool:1:fatjar", "classpath": ["t:helper:1"], "args": ["--input", "[net.minecraft:client:1.21.1-1:srg]", "--output", "{PATCHED}", "--apply", "{BINPATCH}"]}
            ]
        });
        let marker = gp.versions.join("neoforge-21.1.1/installation.json");
        let install = |input: &str| Install {
            profile: profile(input), installer: installer.clone(), installer_sha1: "abc".into(),
            marker: marker.clone(), minecraft: "1.21.1".into(), has_mojmaps: true,
        };
        let index = FileIndex::load();
        let cancel = CancellationToken::new();
        let steps = std::cell::RefCell::new(Vec::new());
        install("{MINECRAFT_JAR}").run(Path::new("java"), &gp, &cancel, |i, n| steps.borrow_mut().push((i, n))).await.unwrap();
        assert_eq!(steps.borrow().last(), Some(&(3, 3)));
        let patched = gp.libraries.join("net/neoforged/neoforge/21.1.1/neoforge-21.1.1-client.jar");
        assert_eq!(std::fs::read_to_string(&patched).unwrap(), "mc|ok+patch|ok");
        assert!(is_installed(&marker, "abc", &gp, &index));
        assert!(!is_installed(&marker, "autre", &gp, &index), "nouvel installeur : on refait");
        // Un fichier fabriqué abîmé relance la fabrication.
        std::fs::write(&patched, "x").unwrap();
        assert!(!is_installed(&marker, "abc", &gp, &index));
        // Un outil qui plante donne une erreur lisible, et rien n'est marqué comme installé.
        let e = install("boom").run(Path::new("java"), &gp, &cancel, |_, _| {}).await.unwrap_err();
        assert_eq!(e.code, "loader-install");
        assert!(e.message.contains("IllegalStateException"), "{}", e.message);
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
