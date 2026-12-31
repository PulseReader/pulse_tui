use std::path::PathBuf;

use crate::paths;

pub const HELP: &str = "PulseReader for the terminal.

Usage:
  pulse-tui [options] [PATH | [user@]host:/path | s3://bucket/folder]...
  pulse-tui -p NAME

Open log files and folders on this computer, on a server over SSH, or in
cloud storage. For a server on another port, write user@host:port/path.
With nothing to open, pulse-tui starts on your saved projects.

Cloud storage:
  s3://bucket/folder                  S3 and compatible stores
  gs://bucket/folder                  Google Cloud Storage
  az://account/container/folder       Azure Blob Storage
  s3://bucket/folder/*                Every file under the folder, and new ones

It signs in as this computer does (aws, gcloud or az). To sign in another
way, add one of ?profile=NAME, ?key=ID (asks for the secret and keeps it in
your keychain), ?key-file=FILE or ?public. ?endpoint=URL and ?region=NAME
also work. Quote addresses that contain ? or *.

Options:
  -p, --project NAME  Open a saved project
      --save NAME     Save what you open as a project
      --projects      List saved projects
      --forget NAME   Delete a saved project
      --all           Load whole logs, not just the last 10,000 lines of each
  -n, --lines N       Load the last N lines of each log
  -i, --key FILE      Sign in to servers with this private key
      --password      Sign in to servers with a password
      --utc           Show times in UTC
      --no-mouse      Leave the mouse to the terminal
  -h, --help          Show this help
  -V, --version       Show the version

Press F1 or g? inside pulse-tui for the keys, and gk to change them.
Changed keys are kept in keybindings.toml (see the README).
";

#[derive(Debug, Default)]
pub struct Options {
    pub targets: Vec<String>,
    pub project: Option<String>,
    pub save: Option<String>,
    pub lines: Option<usize>,
    pub all: bool,
    pub key: Option<PathBuf>,
    pub password: bool,
    pub utc: bool,
    pub no_mouse: bool,
}

#[derive(Debug)]
pub enum Wanted {
    Run(Box<Options>),
    Help,
    Version,
    List,
    Forget(String),
}

pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Wanted, String> {
    let mut options = Options::default();
    let mut only_targets = false;
    while let Some(arg) = args.next() {
        if only_targets || !arg.starts_with('-') || arg == "-" {
            options.targets.push(arg);
            continue;
        }
        let (name, attached) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => {
                (name.to_string(), Some(value.to_string()))
            }
            _ => (arg.clone(), None),
        };
        let mut value = || {
            attached
                .clone()
                .or_else(|| args.next())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("{name} needs a value."))
        };
        match name.as_str() {
            "--" => only_targets = true,
            "-h" | "--help" => return Ok(Wanted::Help),
            "-V" | "--version" => return Ok(Wanted::Version),
            "--projects" => return Ok(Wanted::List),
            "--forget" => return Ok(Wanted::Forget(value()?)),
            "-p" | "--project" => options.project = Some(value()?),
            "--save" => options.save = Some(value()?),
            "--all" => options.all = true,
            "-n" | "--lines" => {
                let text = value()?;
                let count = text.replace(['_', ','], "").parse().ok();
                options.lines = Some(
                    count
                        .filter(|count| *count > 0)
                        .ok_or_else(|| format!("{name} needs a whole number, not {text}."))?,
                );
            }
            "-i" | "--key" => options.key = Some(paths::expanded(&value()?)),
            "--password" => options.password = true,
            "--utc" => options.utc = true,
            "--no-mouse" => options.no_mouse = true,
            _ => return Err(format!("There's no option {name}. Run pulse-tui --help.")),
        }
    }
    if options.key.is_some() && options.password {
        return Err("Use -i or --password, not both.".into());
    }
    if options.all && options.lines.is_some() {
        return Err("Use --all or --lines, not both.".into());
    }
    if options.save.is_some() && options.targets.is_empty() && options.project.is_none() {
        return Err("--save needs something to open.".into());
    }
    Ok(Wanted::Run(Box::new(options)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Wanted, String> {
        parse(line.split_whitespace().map(String::from))
    }

    fn options(line: &str) -> Options {
        match read(line) {
            Ok(Wanted::Run(options)) => *options,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn targets_and_options_mix_in_any_order() {
        let found = options("/var/log --lines=5_000 web:/srv/logs -p api --no-mouse");
        assert_eq!(found.targets, ["/var/log", "web:/srv/logs"]);
        assert_eq!(found.lines, Some(5_000));
        assert_eq!(found.project.as_deref(), Some("api"));
        assert!(found.no_mouse);
        assert_eq!(options("-- -odd.log").targets, ["-odd.log"]);
    }

    #[test]
    fn contradictions_and_typos_are_refused() {
        for line in [
            "--all --lines 5",
            "--lines many",
            "--lines 0",
            "--password -i key",
            "--save api",
            "--colour",
            "-p",
        ] {
            assert!(read(line).is_err(), "{line}");
        }
        assert!(matches!(read("--forget api"), Ok(Wanted::Forget(name)) if name == "api"));
        assert!(matches!(read("x --help"), Ok(Wanted::Help)));
    }
}
