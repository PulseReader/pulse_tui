use pulse_core::Clock;

use crate::{
    app::action::{self, Action},
    app::open,
    app::{App, Modal, Prompt, Screen},
    input::Input,
    ui::rows::Column,
};

const COMMANDS: [&str; 38] = [
    "columns",
    "disconnect",
    "e ",
    "help",
    "keys",
    "noh",
    "open ",
    "projects",
    "q",
    "qa",
    "reconnect",
    "set fields",
    "set file",
    "set follow",
    "set ic",
    "set level",
    "set nofields",
    "set nofile",
    "set nofollow",
    "set noic",
    "set nolevel",
    "set notime",
    "set noutc",
    "set nowrap",
    "set time",
    "set utc",
    "set wrap",
    "tabc",
    "tabe ",
    "tabn",
    "tabp",
    "time ",
    "w",
    "tabnew ",
    "bd",
    "bn",
    "bp",
    "levels",
];

const OPENING: [&str; 7] = ["e", "edit", "o", "open", "tabe", "tabedit", "tabnew"];

pub fn completed(typed: &str) -> Option<String> {
    if let Some((word, path)) = typed.split_once(' ')
        && OPENING.contains(&word)
    {
        return open::complete(path).map(|done| format!("{word} {done}"));
    }
    let fits: Vec<&str> = COMMANDS
        .into_iter()
        .filter(|command| command.starts_with(typed))
        .collect();
    let first = fits.first()?;
    let shared = fits.iter().fold(first.len(), |shared, command| {
        let same = first.bytes().zip(command.bytes()).take(shared);
        same.take_while(|(one, other)| one == other).count()
    });
    (shared > typed.len()).then(|| first[..shared].to_string())
}

impl App {
    pub fn command_line(&mut self) {
        self.count = None;
        self.forget_keys();
        self.notice = None;
        self.modal = Some(Modal::Prompt {
            kind: Prompt::Command,
            input: Input::default(),
        });
    }

    pub fn command(&mut self, typed: &str) {
        let typed = typed.trim();
        if typed.is_empty() {
            return;
        }
        let (word, rest) = typed
            .split_once(char::is_whitespace)
            .map_or((typed, ""), |(word, rest)| (word, rest.trim()));
        let logs = self.screen == Screen::Logs;
        if logs
            && rest.is_empty()
            && let Ok(line) = word.parse()
        {
            return self.goto(line);
        }
        match word {
            "q" | "q!" | "quit" if logs && self.tabs.len() > 1 => self.close_tab(),
            "q" | "q!" | "quit" if logs || self.tabs.is_empty() => self.quit = true,
            "q" | "q!" | "quit" => self.screen = Screen::Logs,
            "qa" | "qa!" | "qall" | "quitall" => self.quit = true,
            word if OPENING.contains(&word) && rest.is_empty() => self.open_browser(),
            word if OPENING.contains(&word) => self.open_text(rest),
            "help" | "h" => self.modal = Some(Modal::Help { top: 0 }),
            "keys" | "keybindings" => self.act(Action::Keys),
            "projects" => self.show_home(),
            "set" | "se" => self.set_option(rest),
            _ if !logs => self.fail(format!("{typed} needs some logs open.")),
            "$" => self.act(Action::Bottom),
            "tabc" | "tabclose" | "bd" | "bdelete" | "close" => self.close_tab(),
            "tabn" | "tabnext" | "bn" | "bnext" => match rest.parse::<usize>() {
                Ok(number) => self.go_tab(number.saturating_sub(1)),
                Err(_) => self.switch_tab(true),
            },
            "tabp" | "tabprevious" | "bp" | "bprevious" => self.switch_tab(false),
            "w" | "write" | "save" if rest.is_empty() => self.prompt(Prompt::SaveAs),
            "w" | "write" | "save" => self.save_as(rest),
            "noh" | "nohl" | "nohlsearch" => self.clear_search(),
            "time" if rest.is_empty() => self.act(Action::Time),
            "time" => self.time_range(rest),
            "levels" => self.act(Action::Levels),
            "columns" | "cols" => self.act(Action::Columns),
            "files" => self.act(Action::Files),
            "reconnect" => self.reconnect(true),
            "disconnect" => self.reconnect(false),
            _ if !action::matching(typed).is_empty() => {
                self.modal = Some(Modal::Palette {
                    input: Input::new(typed),
                    at: 0,
                });
            }
            _ => {
                let help = self.keys.hint(Action::Help);
                let how = if help.is_empty() {
                    String::new()
                } else {
                    format!(" Press {help} for the keys.")
                };
                self.fail(format!("{typed} isn’t a command.{how}"));
            }
        }
    }

    fn set_option(&mut self, option: &str) {
        let (name, on) = match option.strip_prefix("no") {
            Some(name) => (name, false),
            None => (option, true),
        };
        match name {
            "wrap" => (self.wrap, self.shift) = (on, 0),
            "time" => self.columns.set(Column::Time, on),
            "level" => self.columns.set(Column::Level, on),
            "file" => self.columns.set(Column::File, on),
            "fields" => self.columns.set(Column::Fields, on),
            "utc" if (self.clock == Clock::UTC) != on => self.toggle_utc(),
            "utc" => {}
            "ic" | "ignorecase" => {
                if self.tab().is_some_and(|tab| tab.search.match_case == on) {
                    self.flip_search(false);
                }
            }
            "follow" => {
                if self.tab().is_some_and(|tab| tab.follow != on) {
                    self.act(Action::Follow);
                }
            }
            "" => self.say(
                "Options: time, level, file, fields, wrap, utc, follow, ic. Put no in front to turn one off.",
            ),
            _ => self.fail(format!("There’s no option called {option}.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_completes_as_far_as_the_commands_agree() {
        assert_eq!(completed("se"), Some("set ".into()));
        assert_eq!(completed("set nof"), None);
        assert_eq!(completed("set nofie"), Some("set nofields".into()));
        assert_eq!(completed("pro"), Some("projects".into()));
        assert_eq!(completed("d"), Some("disconnect".into()));
        assert_eq!(completed("tab"), None);
        assert_eq!(completed("zz"), None);
        assert_eq!(completed("q"), None);
    }
}
