use std::{
    env, fs,
    path::{Path, PathBuf},
};

use pulse_core::{
    Access, Bucket, EVERY_FILE, FileInfo, FileSet, Location, Place, Server, SignIn, base_name,
    group_files,
};
use pulse_ssh::SshConfig;

use super::label;
use crate::paths;

pub const MOST_TOGETHER: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Computer,
    Server(Server),
    Cloud(Bucket),
}

impl Origin {
    pub fn location(&self) -> Location {
        match self {
            Self::Computer => Location::ThisComputer,
            Self::Server(server) => Location::Server(server.name.clone()),
            Self::Cloud(bucket) => Location::Cloud(bucket.name.clone()),
        }
    }

    pub fn label(&self) -> Option<&str> {
        match self {
            Self::Computer => None,
            Self::Server(server) => Some(label(server)),
            Self::Cloud(bucket) => Some(&bucket.container),
        }
    }

    pub fn address(&self, folder: &str) -> String {
        match self {
            Self::Computer => folder.into(),
            Self::Server(server) => format!("{}:{folder}", label(server)),
            Self::Cloud(bucket) => bucket.address(folder),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Want {
    Ready(Box<Found>),
    Local(String),
    Remote {
        server: Server,
        path: String,
        folder_only: bool,
    },
    Cloud {
        bucket: Bucket,
        path: String,
        folder_only: bool,
    },
    Held {
        origin: Origin,
        folder: String,
        name: String,
    },
}

#[derive(Clone, Debug)]
pub struct Found {
    pub origin: Origin,
    pub folder: String,
    pub set: FileSet,
    pub likely: bool,
}

impl Found {
    pub fn held(origin: Origin, folder: &str, name: &str) -> Self {
        let path = match origin {
            Origin::Cloud(_) if folder.is_empty() => name.into(),
            _ => format!("{}/{name}", folder.trim_end_matches('/')),
        };
        Self {
            origin,
            folder: folder.into(),
            set: FileSet {
                name: name.into(),
                format: None,
                covers: None,
                files: vec![FileInfo {
                    name: name.into(),
                    path,
                    size: 0,
                    modified: None,
                    identity: None,
                    can_read: true,
                }],
            },
            likely: true,
        }
    }
}

#[derive(Debug, Default)]
pub struct SignInChoice {
    pub key: Option<PathBuf>,
    pub password: bool,
}

pub struct Targets {
    pub known: Vec<Server>,
    pub choice: SignInChoice,
}

#[derive(Debug)]
struct Target {
    user: Option<String>,
    host: String,
    port: Option<u16>,
}

impl Target {
    fn parse(text: &str) -> Option<Self> {
        let (user, rest) = match text.rsplit_once('@') {
            Some((user, rest)) => (Some(user), rest),
            None => (None, text),
        };
        let (host, port) = match rest.strip_prefix('[') {
            Some(rest) => {
                let (host, after) = rest.split_once(']')?;
                let port = match after {
                    "" => None,
                    after => Some(after.strip_prefix(':')?.parse().ok()?),
                };
                (host, port)
            }
            None => match rest.split_once(':') {
                Some((host, port)) => (host, Some(port.parse().ok()?)),
                None => (rest, None),
            },
        };
        let clean = !host.is_empty()
            && !host.starts_with('-')
            && !host.contains(['/', ' '])
            && user.is_none_or(|user| !user.is_empty());
        clean.then(|| Self {
            user: user.map(String::from),
            host: host.into(),
            port,
        })
    }
}

fn tidy(path: &str) -> Option<String> {
    if !path.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

fn remote(text: &str) -> Option<(Target, String)> {
    let (label, path) = match text.strip_prefix("ssh://") {
        Some(rest) => rest.split_at(rest.find('/')?),
        None => match with_port(text) {
            Some(split) => split,
            None => {
                let at = text.find(":/")?;
                (&text[..at], &text[at + 1..])
            }
        },
    };
    Some((Target::parse(label)?, tidy(path)?))
}

fn cloud(text: &str) -> Option<Result<Want, String>> {
    let (mut bucket, path) = match Bucket::parse(text) {
        Some(Ok(found)) => found,
        Some(Err(why)) => return Some(Err(why)),
        None if text.starts_with("https://") || text.starts_with("http://") => {
            return Some(Err(format!(
                "{text} isn’t an address pulse-tui can open. For cloud storage, use s3://, gs:// or az://."
            )));
        }
        None => return None,
    };
    if let Access::KeyFile(file) = &bucket.access {
        bucket.access = Access::KeyFile(paths::expanded(&file.to_string_lossy()));
        bucket.name = bucket.default_name();
    }
    let every = match path.strip_suffix(EVERY_FILE) {
        Some("") => Some(String::new()),
        Some(above) => above.strip_suffix('/').map(String::from),
        None => None,
    };
    if let Some(folder) = every {
        return Some(Ok(Want::Held {
            origin: Origin::Cloud(bucket),
            folder,
            name: EVERY_FILE.into(),
        }));
    }
    let (place, _) = text.split_once('?').unwrap_or((text, ""));
    Some(Ok(Want::Cloud {
        folder_only: path.is_empty() || place.ends_with('/'),
        bucket,
        path,
    }))
}

fn with_port(text: &str) -> Option<(&str, &str)> {
    let (label, path) = text.split_at(text.find('/')?);
    let (_, port) = label.rsplit_once(':')?;
    let numbered = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
    numbered.then_some((label, path))
}

impl Targets {
    fn server(&self, target: &Target) -> Server {
        let alias = self.known.iter().find(|held| held.name == target.host);
        let server = match alias {
            Some(alias) if target.user.is_none() && target.port.is_none() => alias.clone(),
            _ => {
                let home = paths::home().unwrap_or_default();
                let entry = SshConfig::load(&home).lookup(&target.host);
                let user = target
                    .user
                    .clone()
                    .or(entry.user)
                    .unwrap_or_else(|| env::var("USER").unwrap_or_default());
                let port = target.port.or(entry.port).unwrap_or(22);
                Server {
                    name: match alias {
                        Some(_) => target.host.clone(),
                        None => format!("{user}@{}:{port}", target.host),
                    },
                    host: entry.host.unwrap_or_else(|| target.host.clone()),
                    sign_in: alias.map_or(SignIn::Agent, |alias| alias.sign_in.clone()),
                    port,
                    user,
                }
            }
        };
        self.signed(server)
    }

    pub fn signed(&self, mut server: Server) -> Server {
        if let Some(key) = &self.choice.key {
            server.sign_in = SignIn::KeyFile(key.clone());
        }
        if self.choice.password {
            server.sign_in = SignIn::Password;
        }
        server
    }

    pub fn want(&self, text: &str) -> Result<Want, String> {
        let local = paths::expanded(text);
        if local.exists() {
            return Ok(Want::Local(text.into()));
        }
        if let Some(cloud) = cloud(text) {
            return cloud;
        }
        if let Some((target, path)) = remote(text) {
            return Ok(Want::Remote {
                server: self.server(&target),
                path,
                folder_only: text.ends_with('/'),
            });
        }
        let looks_remote = text.contains(':') && !text.starts_with(['/', '.', '~']);
        if looks_remote {
            return Err(format!(
                "{text} should look like [user@]host:/full/path, or user@host:port/full/path."
            ));
        }
        Err(format!("There’s no file or folder at {}.", local.display()))
    }
}

pub fn complete(typed: &str) -> Option<String> {
    let remote = typed.contains(':') && !typed.starts_with(['/', '.', '~']);
    if remote || typed.is_empty() {
        return None;
    }
    let (above, start) = typed.split_at(typed.rfind('/').map_or(0, |at| at + 1));
    let folder = if above.is_empty() {
        PathBuf::from(".")
    } else {
        paths::expanded(above)
    };
    let mut names: Vec<(String, bool)> = fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let shown =
                name.starts_with(start) && (start.starts_with('.') || !name.starts_with('.'));
            shown.then(|| (name, entry.path().is_dir()))
        })
        .collect();
    names.sort();
    let (first, is_folder) = names.first()?;
    let mut shared = first.len();
    for (name, _) in &names {
        shared = first
            .char_indices()
            .zip(name.chars())
            .take_while(|((_, left), right)| left == right)
            .last()
            .map_or(0, |((at, c), _)| at + c.len_utf8())
            .min(shared);
    }
    let end = if names.len() == 1 && *is_folder {
        "/"
    } else {
        ""
    };
    let done = format!("{above}{}{end}", &first[..shared]);
    (done != typed).then_some(done)
}

pub fn likely_log(name: &str) -> bool {
    let name = name.to_lowercase();
    if matches!(name.as_str(), "lastlog" | "faillog" | "wtmp" | "btmp") {
        return false;
    }
    name.contains(".log")
        || name.ends_with("log")
        || [
            ".json", ".jsonl", ".ndjson", ".txt", ".out", ".err", ".trace",
        ]
        .iter()
        .any(|ending| name.ends_with(ending))
        || matches!(
            name.as_str(),
            "messages" | "kern" | "auth" | "daemon" | "secure" | "cron" | "debug"
        )
}

pub fn local(files: &dyn Place, text: &str) -> Result<Vec<Found>, String> {
    let given = paths::expanded(text);
    let failed = |error: std::io::Error| format!("{text} can’t be opened: {error}.");
    let listed = |folder: &Path| {
        files
            .list(&folder.to_string_lossy())
            .map(group_files)
            .map_err(|problem| problem.to_string())
    };
    let found = |folder: &Path, set: FileSet, likely: bool| Found {
        origin: Origin::Computer,
        folder: folder.to_string_lossy().into_owned(),
        set,
        likely,
    };
    let real = fs::canonicalize(&given).map_err(failed)?;
    if real.is_dir() {
        let sets: Vec<Found> = listed(&real)?
            .into_iter()
            .filter(|set| !set.name.starts_with('.') && set.files.iter().any(|file| file.can_read))
            .map(|set| {
                let likely = likely_log(&set.name);
                found(&real, set, likely)
            })
            .collect();
        if sets.is_empty() {
            return Err(format!("{text} has no files you can read."));
        }
        return Ok(sets);
    }
    let name = given
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{text} isn’t a log file."))?;
    let parent = match given.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let folder = fs::canonicalize(parent).map_err(failed)?;
    let wanted = base_name(name);
    let set = listed(&folder)?
        .into_iter()
        .find(|set| set.name == wanted || set.files.iter().any(|file| file.name == name))
        .ok_or_else(|| format!("{text} isn’t a regular file."))?;
    if !set.files.iter().any(|file| file.can_read) {
        return Err(format!(
            "{text} can’t be read. Check its permissions, or run pulse-tui with sudo."
        ));
    }
    Ok(vec![found(&folder, set, true)])
}

pub fn remote_found(
    origin: &Origin,
    folder: &str,
    sets: Vec<FileSet>,
    file: Option<&str>,
) -> Vec<Found> {
    let wanted = file.map(base_name);
    sets.into_iter()
        .filter(|set| match (&wanted, file) {
            (Some(wanted), Some(name)) => {
                set.name == *wanted || set.files.iter().any(|held| held.name == name)
            }
            _ => !set.name.starts_with('.'),
        })
        .map(|set| Found {
            origin: origin.clone(),
            folder: set
                .files
                .first()
                .and_then(|held| held.path.rsplit_once('/'))
                .map_or(folder, |(parent, _)| parent)
                .into(),
            likely: file.is_some() || likely_log(&set.name),
            set,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use pulse_sources::LocalFiles;

    use super::*;

    fn targets() -> Targets {
        Targets {
            known: vec![Server {
                name: "web".into(),
                host: "10.0.0.5".into(),
                port: 2222,
                user: "deploy".into(),
                sign_in: SignIn::Agent,
            }],
            choice: SignInChoice::default(),
        }
    }

    fn server_of(text: &str) -> (Server, String, bool) {
        match targets().want(text) {
            Ok(Want::Remote {
                server,
                path,
                folder_only,
            }) => (server, path, folder_only),
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn server_paths_are_read_like_scp() {
        let (server, path, folder_only) = server_of("web:/var/log/app/");
        assert_eq!((server.name.as_str(), server.port), ("web", 2222));
        assert_eq!((path.as_str(), folder_only), ("/var/log/app", true));
        let (server, path, _) = server_of("me@10.1.1.1:2200:/logs/../var/x.log");
        assert_eq!(server.name, "me@10.1.1.1:2200");
        assert_eq!((server.user.as_str(), server.port), ("me", 2200));
        assert_eq!(path, "/var/x.log");
        let (server, _, _) = server_of("ssh://me@[::1]:2222/logs");
        assert_eq!((server.host.as_str(), server.port), ("::1", 2222));
        let (server, path, folder_only) = server_of("me@127.0.0.1:2222/tmp/pulse/log");
        assert_eq!(server.name, "me@127.0.0.1:2222");
        assert_eq!((server.host.as_str(), server.port), ("127.0.0.1", 2222));
        assert_eq!((path.as_str(), folder_only), ("/tmp/pulse/log", false));
        let (server, path, _) = server_of("web:2200/logs/a:/b.log");
        assert_eq!((server.port, path.as_str()), (2200, "/logs/a:/b.log"));
        let (server, _, _) = server_of("[::1]:2222/logs");
        assert_eq!((server.host.as_str(), server.port), ("::1", 2222));
        for refused in [
            "web:logs",
            "me@127.0.0.1:2222",
            "web:70000/var",
            "-oProxyCommand=x:/var",
            "@web:/var",
            "no/such/file",
        ] {
            assert!(targets().want(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn cloud_addresses_are_told_from_server_paths() {
        let cloud = |text: &str| match targets().want(text) {
            Ok(Want::Cloud {
                bucket,
                path,
                folder_only,
            }) => (bucket, path, folder_only),
            other => panic!("{text}: {other:?}"),
        };
        let (bucket, path, folder_only) = cloud("s3://acme-logs/api/production/");
        assert_eq!(bucket.name, "s3://acme-logs");
        assert_eq!((path.as_str(), folder_only), ("api/production", true));
        let (bucket, path, folder_only) = cloud("gs://acme-logs/api/app.log?public");
        assert_eq!(bucket.access, Access::Public);
        assert_eq!((path.as_str(), folder_only), ("api/app.log", false));
        let (_, path, folder_only) = cloud("az://account/container");
        assert_eq!((path.as_str(), folder_only), ("", true));
        let (bucket, _, _) = cloud("gs://acme-logs?key-file=~/sa.json");
        let Access::KeyFile(file) = &bucket.access else {
            panic!("{bucket:?}");
        };
        assert!(!file.starts_with("~"), "{file:?}");
        for (text, folder) in [("s3://acme-logs/*", ""), ("s3://acme-logs/api/*", "api")] {
            match targets().want(text) {
                Ok(Want::Held {
                    origin: Origin::Cloud(_),
                    folder: found,
                    name,
                }) => assert_eq!((found.as_str(), name.as_str()), (folder, EVERY_FILE)),
                other => panic!("{text}: {other:?}"),
            }
        }
        for refused in ["s3://", "az://account", "https://example.com/app.log"] {
            assert!(targets().want(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn a_chosen_key_or_password_replaces_the_usual_sign_in() {
        let mut held = targets();
        held.choice.password = true;
        let Ok(Want::Remote { server, .. }) = held.want("web:/logs") else {
            panic!("not a server path");
        };
        assert_eq!(server.sign_in, SignIn::Password);
    }

    #[test]
    fn folders_and_files_become_log_sets() {
        let base = std::env::temp_dir().join(format!("pulse_tui-open-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        for name in ["app.log", "app.log.1", "notes.bin", ".hidden.log"] {
            fs::write(base.join(name), "x\n").unwrap();
        }
        let files = LocalFiles::new();
        let found = local(&files, &base.to_string_lossy()).unwrap();
        let names: Vec<_> = found
            .iter()
            .map(|found| (found.set.name.as_str(), found.likely))
            .collect();
        assert_eq!(names, [("app.log", true), ("notes.bin", false)]);
        let found = local(&files, &base.join("app.log.1").to_string_lossy()).unwrap();
        assert_eq!(found[0].set.name, "app.log");
        assert_eq!(found[0].set.files.len(), 2);
        assert!(local(&files, &base.join("missing.log").to_string_lossy()).is_err());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn tab_completes_what_is_shared() {
        let base = std::env::temp_dir().join(format!("pulse_tui-complete-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("services")).unwrap();
        for name in ["app-one.log", "app-two.log", ".secret"] {
            fs::write(base.join(name), "x\n").unwrap();
        }
        let typed = |end: &str| format!("{}/{end}", base.display());
        assert_eq!(complete(&typed("a")), Some(typed("app-")));
        assert_eq!(complete(&typed("s")), Some(typed("services/")));
        assert_eq!(complete(&typed("app-t")), Some(typed("app-two.log")));
        assert_eq!(complete(&typed("app-")), None);
        assert_eq!(complete(&typed("none")), None);
        assert_eq!(complete("web:/var/lo"), None);
        fs::remove_dir_all(base).unwrap();
    }
}
