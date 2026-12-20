//! Meister's XDG config file:
//! `$XDG_CONFIG_HOME/meister/meister.toml` (XDG_CONFIG_HOME
//! resolved env-first; `~/.config` when it is unset or empty).
//!
//! Precedence for every setting: environment override > this
//! file > compiled-in default. A missing file is not an error —
//! the defaults apply, exactly as before this file existed. A
//! file that exists but does not parse is a startup refusal in
//! `main` (see [`init`]): a config the operator wrote and the
//! server silently ignored would be worse than no config at all.
//!
//! The parsed file is held in a process-global set once by
//! `main` at startup ([`init`]); the store layer reads it through
//! [`global`]. When no `init` happened (unit tests), `global`
//! lazily loads the default XDG path.

use std::path::PathBuf;
use std::sync::OnceLock;

/// The settings meister reads from its config file. Every field
/// is optional; an absent field falls through to the next
/// precedence layer.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileConfig {
    /// The served surface profile (env `MEISTER_PROFILE`
    /// outranks this; an unknown name refuses startup, exactly
    /// as an unknown env value does).
    pub profile: Option<String>,
    /// Root holding one directory per project (env
    /// `MEISTER_PROJECTS_ROOT` outranks this; the XDG data-home
    /// derivation sits below this file).
    pub projects_root: Option<PathBuf>,
    /// Root for emitted bundles (env `MEISTER_EMIT_ROOT`
    /// outranks this).
    pub emit_root: Option<PathBuf>,
}

static GLOBAL: OnceLock<FileConfig> = OnceLock::new();

/// Resolve the config file path: an explicit `--config` path
/// wins; otherwise `$XDG_CONFIG_HOME/meister/meister.toml`, with
/// `$HOME/.config` as the XDG fallback. `None` when neither
/// XDG_CONFIG_HOME nor HOME is set (no file layer then).
pub fn config_path(explicit: Option<&std::path::Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return Some(path.to_path_buf());
    }
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
    };
    Some(base.join("meister").join("meister.toml"))
}

/// Load the config file at the resolved path. Missing file →
/// all-default `FileConfig`. Unreadable or malformed file →
/// `Err` carrying a message for the caller to refuse startup
/// with.
pub fn load(explicit: Option<&std::path::Path>) -> Result<FileConfig, String> {
    let Some(path) = config_path(explicit) else {
        return Ok(FileConfig::default());
    };
    if !path.exists() {
        return Ok(FileConfig::default());
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("meister: cannot read config {}: {e}", path.display()))?;
    toml::from_str(&text)
        .map_err(|e| format!("meister: invalid config {}: {e}", path.display()))
}

/// Load the file and install it as the process-global config.
/// Called once by `main` before anything is served.
pub fn init(explicit: Option<&std::path::Path>) -> Result<(), String> {
    let cfg = load(explicit)?;
    let _ = GLOBAL.set(cfg);
    Ok(())
}

/// The process-global config. Lazily loads the default XDG path
/// when `init` was never called; a malformed file in that lazy
/// path degrades to defaults (startup refusal is `main`'s job,
/// and `main` always inits first).
pub fn global() -> &'static FileConfig {
    GLOBAL.get_or_init(|| load(None).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_keys_and_rejects_unknown() {
        let cfg: FileConfig = toml::from_str(
            "profile = \"core\"\nprojects_root = \"/srv/projects\"\n",
        )
        .expect("valid file parses");
        assert_eq!(cfg.profile.as_deref(), Some("core"));
        assert_eq!(cfg.projects_root, Some(PathBuf::from("/srv/projects")));
        assert!(toml::from_str::<FileConfig>("bogus = 1\n").is_err());
        assert!(FileConfig::default().emit_root.is_none());
    }
}
