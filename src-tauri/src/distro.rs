//! Lecture de distribution-gpnsmp.json (créé par outils/creer-distribution.py).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::download::{DlItem, Hash};
use crate::error::{AppError, AppResult};
use crate::maven::MavenId;
use crate::paths::{self, GamePaths};

/// Adresses de la distribution, essayées dans l'ordre.
pub const DISTRO_URLS: &[&str] = &[
    "https://dl.foudremagic.fr/gpn/distribution-gpnsmp.json",
    "http://54.36.182.246:25568/gpn/distribution-gpnsmp.json",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Distribution {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub rss: Option<String>,
    pub servers: Vec<Server>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub version: String,
    pub address: String,
    pub minecraft_version: String,
    #[serde(default)]
    pub main_server: bool,
    #[serde(default)]
    pub autoconnect: bool,
    /// Chargeur de mods installé par le launcher (NeoForge).
    #[serde(default)]
    pub loader: Option<Loader>,
    #[serde(default)]
    pub java_options: Option<serde_json::Value>,
    #[serde(default)]
    pub modules: Vec<Module>,
}

/// Chargeur de mods : `{ "type": "neoforge", "version": "21.1.x" }`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Loader {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: String,
    /// Autre adresse pour l'installeur (facultatif, le site de NeoForge par défaut).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Module {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub classpath: Option<bool>,
    #[serde(default)]
    pub required: Option<Required>,
    /// Fichier que le joueur peut modifier : remplacé seulement quand une nouvelle version est publiée.
    #[serde(default)]
    pub keep_user_changes: bool,
    pub artifact: Artifact,
    #[serde(default)]
    pub sub_modules: Vec<Module>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Required {
    #[serde(default)]
    pub value: Option<bool>,
    #[serde(default)]
    pub def: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    #[serde(default)]
    pub size: u64,
    #[serde(rename = "MD5", default)]
    pub md5: Option<String>,
    pub url: String,
    #[serde(default)]
    pub path: Option<String>,
}

impl Server {
    /// (hôte, port) de l'adresse du serveur.
    pub fn host_port(&self) -> (String, u16) {
        match self.address.rsplit_once(':') {
            Some((h, p)) if p.parse::<u16>().is_ok() => (h.to_string(), p.parse().unwrap()),
            _ => (self.address.clone(), 25565),
        }
    }

}

impl Module {
    pub fn is_required(&self) -> bool {
        self.required.as_ref().and_then(|r| r.value).unwrap_or(true)
    }

    pub fn default_enabled(&self) -> bool {
        self.required.as_ref().and_then(|r| r.def).unwrap_or(true)
    }

    pub fn maven(&self) -> Option<MavenId> {
        MavenId::parse(&self.id)
    }

    /// Clé utilisée pour mémoriser l'état d'un mod optionnel (identique à l'ancien launcher).
    pub fn option_key(&self) -> String {
        self.maven().map(|m| m.versionless()).unwrap_or_else(|| self.id.clone())
    }

    pub fn is_mod(&self) -> bool {
        matches!(self.kind.as_str(), "NeoForgeMod" | "ForgeMod" | "FabricMod")
    }

    pub fn is_library(&self) -> bool {
        matches!(self.kind.as_str(), "Library" | "ForgeHosted" | "Forge" | "Fabric" | "LiteLoader")
    }

    /// Nom de fichier d'un mod dans le dossier mods : celui de l'URL.
    pub fn mod_file_name(&self) -> String {
        let last = self.artifact.url.rsplit('/').next().unwrap_or("");
        let last = last.split(['?', '#']).next().unwrap_or("");
        let decoded = urlencoding::decode(last).map(|s| s.into_owned()).unwrap_or_else(|_| last.to_string());
        let clean: String = decoded
            .chars()
            .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
            .collect();
        let clean = clean.trim().trim_matches('.').to_string();
        if clean.is_empty() {
            let m = self.maven();
            m.map(|m| format!("{}-{}.{}", m.artifact, m.version, m.extension))
                .unwrap_or_else(|| format!("{}.jar", self.id.replace([':', '@'], "_")))
        } else {
            clean
        }
    }
}

/// Ce qu'il faut pour lancer le serveur, une fois la distribution interprétée.
#[derive(Debug, Default)]
pub struct ServerFiles {
    /// Tous les fichiers à vérifier / télécharger.
    pub downloads: Vec<DlItem>,
    /// Bibliothèques du serveur à mettre dans le classpath : clé sans version → chemin.
    pub classpath_libs: Vec<(String, PathBuf)>,
    /// Fichiers attendus dans le dossier mods (tout le reste y sera supprimé).
    pub expected_mods: HashSet<String>,
    /// Fichiers que le joueur peut modifier : chemin → version publiée (son empreinte).
    pub keep_user: HashMap<PathBuf, String>,
}

/// Interprète les modules d'un serveur : où va chaque fichier, ce qui est activé,
/// ce qui part dans le classpath.
pub fn resolve_server(server: &Server, gp: &GamePaths, optional: &HashMap<String, bool>) -> AppResult<ServerFiles> {
    let instance = gp.instance(&server.id);
    let mods_dir = instance.join("mods");
    let mut out = ServerFiles::default();
    let mut used_names: HashSet<String> = HashSet::new();

    fn walk(
        m: &Module,
        gp: &GamePaths,
        instance: &Path,
        mods_dir: &Path,
        optional: &HashMap<String, bool>,
        used_names: &mut HashSet<String>,
        out: &mut ServerFiles,
    ) -> AppResult<()> {
        // Mods optionnels désactivés : ni téléchargés, ni gardés dans le dossier mods.
        if !m.is_required() {
            let enabled = optional.get(&m.option_key()).copied().unwrap_or_else(|| m.default_enabled());
            if !enabled {
                return Ok(());
            }
        }

        let bad = || {
            AppError::other(
                tr!("Distribution invalide", "Invalid distribution"),
                tr!("Le module « {} » ({}) a un emplacement invalide.", "The module “{}” ({}) has an invalid location.", m.name, m.id),
            )
        };

        let path = match m.kind.as_str() {
            k if m.is_library() => {
                let rel = match &m.artifact.path {
                    Some(p) => p.clone(),
                    None => m.maven().ok_or_else(bad)?.path(),
                };
                let _ = k;
                paths::safe_join(&gp.libraries, &rel).ok_or_else(bad)?
            }
            _ if m.is_mod() => {
                let mut name = m.mod_file_name();
                let key = name.to_lowercase();
                if used_names.contains(&key) {
                    // Deux mods avec le même nom de fichier : on préfixe par l'artefact.
                    let prefix = m.maven().map(|x| x.artifact).unwrap_or_else(|| "mod".into());
                    name = format!("{prefix}-{name}");
                }
                used_names.insert(name.to_lowercase());
                out.expected_mods.insert(name.to_lowercase());
                mods_dir.join(name)
            }
            _ => {
                // File (et types inconnus) : relatif au dossier de l'instance.
                let rel = match &m.artifact.path {
                    Some(p) => p.clone(),
                    None => m.maven().ok_or_else(bad)?.path(),
                };
                let p = paths::safe_join(instance, &rel).ok_or_else(bad)?;
                if p.parent().map(|d| paths::path_key(d) == paths::path_key(mods_dir)).unwrap_or(false) {
                    if let Some(n) = p.file_name() {
                        out.expected_mods.insert(n.to_string_lossy().to_lowercase());
                    }
                }
                p
            }
        };

        if m.keep_user_changes {
            let version = m.artifact.md5.clone().unwrap_or_else(|| m.artifact.size.to_string());
            out.keep_user.insert(path.clone(), version.to_lowercase());
        }

        if m.is_library() && m.classpath.unwrap_or(true) {
            let key = m.maven().map(|x| x.versionless()).unwrap_or_else(|| m.id.clone());
            out.classpath_libs.push((key, path.clone()));
        }

        out.downloads.push(DlItem {
            url: m.artifact.url.clone(),
            path,
            size: (m.artifact.size > 0).then_some(m.artifact.size),
            hash: m.artifact.md5.as_ref().filter(|h| h.len() == 32).map(|h| Hash::Md5(h.to_lowercase())),
            kind: if m.is_mod() { "mod" } else if m.is_library() { "library" } else { "file" },
        });

        for sub in &m.sub_modules {
            walk(sub, gp, instance, mods_dir, optional, used_names, out)?;
        }
        Ok(())
    }

    for m in &server.modules {
        walk(m, gp, &instance, &mods_dir, optional, &mut used_names, &mut out)?;
    }
    Ok(out)
}

/// Mods optionnels du serveur, pour l'écran des réglages.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionalMod {
    pub key: String,
    pub name: String,
    pub enabled: bool,
}

pub fn optional_mods(server: &Server, optional: &HashMap<String, bool>) -> Vec<OptionalMod> {
    server
        .modules
        .iter()
        .filter(|m| m.is_mod() && !m.is_required())
        .map(|m| OptionalMod {
            key: m.option_key(),
            name: m.name.clone(),
            enabled: optional.get(&m.option_key()).copied().unwrap_or_else(|| m.default_enabled()),
        })
        .collect()
}

/// Télécharge la distribution (avec repli sur la copie locale si le serveur ne répond pas).
pub async fn fetch(client: &reqwest::Client) -> AppResult<(Distribution, bool)> {
    let cache = paths::launcher_dir().join("distribution-gpnsmp.json");
    let mut last_err = String::new();
    for url in DISTRO_URLS {
        for attempt in 0..2 {
            match fetch_one(client, url).await {
                Ok((distro, raw)) => {
                    if let Some(dir) = cache.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let tmp = cache.with_extension("json.tmp");
                    if std::fs::write(&tmp, &raw).is_ok() {
                        let _ = std::fs::rename(&tmp, &cache);
                    }
                    return Ok((distro, false));
                }
                Err(e) => {
                    tracing::warn!("Distribution {url} (essai {}) : {e}", attempt + 1);
                    last_err = e;
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                }
            }
        }
    }
    match std::fs::read_to_string(&cache).ok().and_then(|t| serde_json::from_str::<Distribution>(&t).ok()) {
        Some(d) => {
            tracing::warn!("Distribution hors ligne : copie locale utilisée");
            Ok((d, true))
        }
        None => Err(AppError::network(tr!("Impossible de récupérer la liste des fichiers du serveur", "Couldn't fetch the server's file list"), last_err)),
    }
}

async fn fetch_one(client: &reqwest::Client, url: &str) -> Result<(Distribution, String), String> {
    let res = client
        .get(url)
        .header("Cache-Control", "no-cache")
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status()));
    }
    let raw = res.text().await.map_err(|e| e.to_string())?;
    let distro: Distribution = serde_json::from_str(&raw).map_err(|e| tr!("JSON invalide : {e}", "invalid JSON: {e}"))?;
    if distro.servers.is_empty() {
        return Err(tr!("aucun serveur", "no server"));
    }
    Ok((distro, raw))
}

impl Distribution {
    pub fn main_server(&self) -> Option<&Server> {
        self.servers.iter().find(|s| s.main_server).or_else(|| self.servers.first())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_example_distribution() {
        let d: Distribution = serde_json::from_str(include_str!("../tests/distribution.json")).unwrap();
        let s = d.main_server().unwrap();
        let loader = s.loader.as_ref().unwrap();
        assert_eq!((loader.kind.as_str(), loader.version.starts_with("21.1.")), ("neoforge", true));
        let gp = GamePaths::new(PathBuf::from("/data"));
        let files = resolve_server(s, &gp, &HashMap::new()).unwrap();
        // Les mods vont dans instances/<id>/mods avec le nom de l'URL (décodé).
        let has = |f: &ServerFiles, p: &str| f.downloads.iter().any(|d| d.path == Path::new(p));
        assert!(has(&files, "/data/instances/GPNSMP/mods/exemple-obligatoire+1.21.1.jar"));
        assert!(files.expected_mods.contains("exemple-obligatoire+1.21.1.jar"));
        // Mod optionnel désactivé par défaut : absent, puis présent si le joueur l'active.
        assert!(!files.expected_mods.contains("exemple-optionnel.jar"));
        let on = HashMap::from([("exemple-optionnel".to_string(), true)]);
        assert!(resolve_server(s, &gp, &on).unwrap().expected_mods.contains("exemple-optionnel.jar"));
        assert_eq!(optional_mods(s, &on)[0].key, "exemple-optionnel");
        // Les autres fichiers restent dans l'instance ; options.txt garde les réglages du joueur.
        assert!(has(&files, "/data/instances/GPNSMP/config/exemple.toml"));
        assert_eq!(files.keep_user.keys().collect::<Vec<_>>(), [Path::new("/data/instances/GPNSMP/options.txt")]);
    }
}
