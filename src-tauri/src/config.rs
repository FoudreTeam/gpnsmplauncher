//! Réglages et comptes, enregistrés dans launcher.json (dossier du launcher).
//! Au premier démarrage, les comptes et réglages de l'ancien launcher (config.json)
//! sont importés pour que personne n'ait à se reconnecter.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GameSettings {
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
    pub auto_connect: bool,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self { width: 1280, height: 720, fullscreen: false, auto_connect: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct JavaSettings {
    pub min_ram_mb: u32,
    pub max_ram_mb: u32,
    /// Java choisi à la main. Vide : Java fourni par le launcher (recommandé).
    pub executable: Option<String>,
    pub jvm_args: Vec<String>,
}

impl Default for JavaSettings {
    fn default() -> Self {
        let max = crate::system::recommended_ram_mb();
        Self { min_ram_mb: 2048.min(max), max_ram_mb: max, executable: None, jvm_args: Vec::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LauncherSettings {
    /// Dossier des fichiers du jeu. Vide : dossier par défaut (.gpnsmp).
    pub data_directory: Option<String>,
    /// Réduit le launcher pendant que le jeu tourne.
    pub hide_while_playing: bool,
    pub allow_prerelease: bool,
    /// Animations réduites (machines modestes ou préférence personnelle).
    pub reduced_motion: bool,
    /// Langue de l'interface : « system » (langue du système), « fr » ou « en ».
    pub language: String,
    /// Taille de l'interface (zoom du launcher), de 1.0 à 2.0. S'ajoute à la taille du texte de Windows.
    pub ui_scale: f64,
    /// Interface plus lisible : fonds opaques, contrastes renforcés, pas d'effet de verre.
    pub high_contrast: bool,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            data_directory: None,
            hide_while_playing: true,
            allow_prerelease: false,
            reduced_motion: false,
            language: "system".into(),
            ui_scale: 1.0,
            high_contrast: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub game: GameSettings,
    pub java: JavaSettings,
    pub launcher: LauncherSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub uuid: String,
    pub name: String,
    pub mc_token: String,
    /// Expiration du jeton Minecraft (millisecondes depuis 1970).
    pub mc_expires_at: i64,
    pub ms_access_token: String,
    pub ms_refresh_token: String,
    pub ms_expires_at: i64,
    #[serde(default)]
    pub xuid: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub format: u32,
    pub settings: Settings,
    pub accounts: Vec<Account>,
    pub selected_account: Option<String>,
    /// Mods optionnels : identifiant sans version → activé.
    pub optional_mods: HashMap<String, bool>,
    /// Le jeu a déjà été lancé avec succès au moins une fois.
    pub launched_once: bool,
}

pub const CONFIG_FORMAT: u32 = 1;

impl Config {
    pub fn path() -> PathBuf {
        paths::launcher_dir().join("launcher.json")
    }

    /// Charge launcher.json, ou crée une configuration neuve.
    pub fn load() -> Self {
        let path = Self::path();
        if let Ok(text) = std::fs::read_to_string(&path) {
            match serde_json::from_str::<Config>(text.trim_start_matches('\u{feff}')) {
                Ok(mut cfg) => {
                    cfg.sanitize();
                    return cfg;
                }
                Err(err) => {
                    tracing::error!("launcher.json illisible ({err}), sauvegarde et réinitialisation");
                    let _ = std::fs::copy(&path, path.with_extension("json.corrompu"));
                }
            }
        }
        let mut cfg = Self::default();
        cfg.format = CONFIG_FORMAT;
        cfg.sanitize();
        if let Err(err) = cfg.save() {
            tracing::error!("Impossible d'enregistrer la configuration : {err}");
        }
        cfg
    }

    /// Enregistre de façon atomique (fichier temporaire puis renommage).
    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &path)
    }

    fn sanitize(&mut self) {
        let j = &mut self.settings.java;
        j.max_ram_mb = j.max_ram_mb.clamp(1024, crate::system::max_allocatable_ram_mb());
        j.min_ram_mb = j.min_ram_mb.clamp(512, j.max_ram_mb);
        if j.executable.as_deref().map(str::trim).unwrap_or("").is_empty() {
            j.executable = None;
        }
        j.jvm_args.retain(|a| !a.trim().is_empty());
        let g = &mut self.settings.game;
        g.width = g.width.clamp(640, 7680);
        g.height = g.height.clamp(480, 4320);
        if self.settings.launcher.data_directory.as_deref().map(str::trim).unwrap_or("").is_empty() {
            self.settings.launcher.data_directory = None;
        }
        let lang = &mut self.settings.launcher.language;
        if !matches!(lang.as_str(), "system" | "fr" | "en") {
            *lang = "system".into();
        }
        let scale = &mut self.settings.launcher.ui_scale;
        *scale = if scale.is_finite() { scale.clamp(1.0, 2.0) } else { 1.0 };
        if let Some(sel) = &self.selected_account {
            if !self.accounts.iter().any(|a| &a.uuid == sel) {
                self.selected_account = None;
            }
        }
        if self.selected_account.is_none() {
            self.selected_account = self.accounts.first().map(|a| a.uuid.clone());
        }
    }

    pub fn data_dir(&self) -> PathBuf {
        self.settings
            .launcher
            .data_directory
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or_else(paths::default_data_dir)
    }

    pub fn game_paths(&self) -> paths::GamePaths {
        paths::GamePaths::new(self.data_dir())
    }

    pub fn selected_account(&self) -> Option<&Account> {
        let sel = self.selected_account.as_ref()?;
        self.accounts.iter().find(|a| &a.uuid == sel)
    }

    pub fn upsert_account(&mut self, account: Account) {
        self.selected_account = Some(account.uuid.clone());
        if let Some(existing) = self.accounts.iter_mut().find(|a| a.uuid == account.uuid) {
            *existing = account;
        } else {
            self.accounts.push(account);
        }
    }

    pub fn remove_account(&mut self, uuid: &str) {
        self.accounts.retain(|a| a.uuid != uuid);
        if self.selected_account.as_deref() == Some(uuid) {
            self.selected_account = self.accounts.first().map(|a| a.uuid.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_out_of_range_values() {
        let mut c: Config = serde_json::from_str(
            r#"{"settings":{"java":{"minRamMb":99999,"maxRamMb":1},"launcher":{"language":"xx","uiScale":9}},"selectedAccount":"absent"}"#,
        )
        .unwrap();
        c.sanitize();
        assert_eq!((c.settings.java.min_ram_mb, c.settings.java.max_ram_mb), (1024, 1024));
        assert_eq!(c.settings.launcher.language, "system");
        assert_eq!(c.settings.launcher.ui_scale, 2.0);
        assert_eq!(c.selected_account, None);
    }
}
