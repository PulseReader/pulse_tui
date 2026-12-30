use std::{env, path::PathBuf};

pub fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

pub fn data_folder() -> Option<PathBuf> {
    if let Some(own) = env::var_os("PULSE_TUI_HOME").filter(|own| !own.is_empty()) {
        return Some(own.into());
    }
    if cfg!(target_os = "macos") {
        return Some(home()?.join("Library/Application Support/PulseReader TUI"));
    }
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(home()?.join(".local/share")))
        .map(|data| data.join("pulsereader-tui"))
}

const KEYS: &str = "keybindings.toml";
const CONFIG: &str = "pulsereader-tui";

pub fn keys_file() -> Option<PathBuf> {
    let set = |name| env::var_os(name).filter(|value| !value.is_empty());
    keys_in(
        set("PULSE_TUI_HOME").map(PathBuf::from),
        set("XDG_CONFIG_HOME").map(PathBuf::from),
        home(),
        cfg!(target_os = "macos"),
    )
}

fn keys_in(
    own: Option<PathBuf>,
    config: Option<PathBuf>,
    home: Option<PathBuf>,
    mac: bool,
) -> Option<PathBuf> {
    if let Some(own) = own {
        return Some(own.join(KEYS));
    }
    if let Some(config) = config.filter(|path| path.is_absolute()) {
        return Some(config.join(CONFIG).join(KEYS));
    }
    let home = home?;
    let dotted = home.join(".config").join(CONFIG).join(KEYS);
    if mac && !dotted.exists() {
        return Some(
            home.join("Library/Application Support/PulseReader TUI")
                .join(KEYS),
        );
    }
    Some(dotted)
}

pub fn expanded(path: &str) -> PathBuf {
    let found = match path.strip_prefix('~') {
        Some("") => home(),
        Some(rest) => rest
            .strip_prefix('/')
            .and_then(|rest| Some(home()?.join(rest))),
        None => None,
    };
    found.unwrap_or_else(|| PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::*;

    #[test]
    fn the_keys_file_is_in_the_usual_place_for_each_system() {
        let home = env::temp_dir().join(format!("pulse_tui-home-{}", std::process::id()));
        let at = |own: Option<&str>, config: Option<&str>, mac| {
            let owned = |path: Option<&str>| path.map(PathBuf::from);
            keys_in(owned(own), owned(config), Some(home.clone()), mac).unwrap()
        };
        let dotted = home.join(".config/pulsereader-tui/keybindings.toml");
        let native = home.join("Library/Application Support/PulseReader TUI/keybindings.toml");
        assert_eq!(at(None, None, false), dotted);
        assert_eq!(at(None, Some("relative"), false), dotted);
        assert_eq!(at(None, None, true), native);
        assert_eq!(
            at(None, Some("/etc/mine"), true),
            Path::new("/etc/mine/pulsereader-tui/keybindings.toml")
        );
        assert_eq!(
            at(Some("/data"), Some("/etc/mine"), true),
            Path::new("/data/keybindings.toml")
        );
        fs::create_dir_all(dotted.parent().unwrap()).unwrap();
        fs::write(&dotted, "").unwrap();
        assert_eq!(at(None, None, true), dotted);
        fs::remove_dir_all(&home).unwrap();
    }
}
