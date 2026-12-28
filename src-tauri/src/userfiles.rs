//! Fichiers que le joueur peut modifier (options.txt, configurations…).
//!
//! Un fichier marqué `keepUserChanges` dans la distribution n'est écrit que s'il manque ou si
//! l'équipe en publie une nouvelle version : les réglages du joueur ne sont pas écrasés à chaque
//! lancement.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::download::DlItem;
use crate::paths;

fn record_path(instance: &Path) -> PathBuf {
    instance.join(".gpnsmp-fichiers.json")
}

fn load(instance: &Path) -> HashMap<String, String> {
    std::fs::read(record_path(instance)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Retire de la liste les fichiers déjà installés dans leur version actuelle.
pub fn skip_installed(instance: &Path, keep: &HashMap<PathBuf, String>, items: Vec<DlItem>) -> Vec<DlItem> {
    if keep.is_empty() {
        return items;
    }
    let done = load(instance);
    items
        .into_iter()
        .filter(|i| match keep.get(&i.path) {
            Some(version) => !i.path.is_file() || done.get(&paths::path_key(&i.path)) != Some(version),
            None => true,
        })
        .collect()
}

/// Note la version installée de chaque fichier, une fois tout téléchargé.
pub fn remember(instance: &Path, keep: &HashMap<PathBuf, String>) {
    let record: HashMap<String, &String> = keep.iter().map(|(p, v)| (paths::path_key(p), v)).collect();
    if keep.is_empty() {
        return;
    }
    if let Err(e) = std::fs::write(record_path(instance), serde_json::to_vec(&record).unwrap_or_default()) {
        tracing::warn!("Suivi des fichiers du joueur non enregistré : {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_player_changes_until_new_version() {
        let dir = std::env::temp_dir().join(format!("gpn-user-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("options.txt");
        let item = || DlItem { url: "u".into(), path: path.clone(), size: None, hash: None, kind: "file" };
        let v = |s: &str| HashMap::from([(path.clone(), s.to_string())]);
        // Absent : on l'installe.
        assert_eq!(skip_installed(&dir, &v("1"), vec![item()]).len(), 1);
        std::fs::write(&path, "touches du joueur").unwrap();
        remember(&dir, &v("1"));
        // Modifié par le joueur, même version : on n'y touche pas.
        assert_eq!(skip_installed(&dir, &v("1"), vec![item()]).len(), 0);
        // Nouvelle version publiée : on le remplace.
        assert_eq!(skip_installed(&dir, &v("2"), vec![item()]).len(), 1);
        // Supprimé : on le remet.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(skip_installed(&dir, &v("1"), vec![item()]).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
