use std::{
    fs,
    io::{self, ErrorKind},
    path::Path,
};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use toml_edit::{Array, Document, DocumentMut, Item, TomlError, Value, value};

use crate::app::action::Action;

pub const LONGEST: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub code: KeyCode,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

pub type Binding = Vec<Chord>;

impl Chord {
    pub fn new(code: KeyCode, ctrl: bool, alt: bool, shift: bool) -> Self {
        let (code, shift) = match code {
            KeyCode::Char(letter) if ctrl => (KeyCode::Char(letter.to_ascii_lowercase()), false),
            KeyCode::Char(letter) if shift => (KeyCode::Char(letter.to_ascii_uppercase()), false),
            KeyCode::Char(_) | KeyCode::BackTab => (code, false),
            KeyCode::Tab if shift => (KeyCode::BackTab, false),
            KeyCode::F(14) => (KeyCode::Menu, shift),
            code => (code, shift),
        };
        Self {
            code,
            ctrl,
            alt,
            shift,
        }
    }

    pub fn of(key: KeyEvent) -> Self {
        let held = |modifier| key.modifiers.contains(modifier);
        Self::new(
            key.code,
            held(KeyModifiers::CONTROL),
            held(KeyModifiers::ALT),
            held(KeyModifiers::SHIFT),
        )
    }

    pub fn bare(self) -> bool {
        !self.ctrl && !self.alt && !self.shift
    }

    pub fn writable(self) -> bool {
        matches!(
            self.code,
            KeyCode::Char(_)
                | KeyCode::Enter
                | KeyCode::Esc
                | KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::Backspace
                | KeyCode::Delete
                | KeyCode::Insert
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::PageUp
                | KeyCode::PageDown
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Menu
                | KeyCode::F(1..=24)
        )
    }

    fn letter(self) -> Option<char> {
        match self.code {
            KeyCode::Char(letter) if !self.ctrl && !self.alt && !matches!(letter, ' ' | ',') => {
                Some(letter)
            }
            _ => None,
        }
    }

    fn name(self, written: bool) -> String {
        let mut out = String::new();
        for (held, prefix) in [
            (self.ctrl, "Ctrl-"),
            (self.alt, "Alt-"),
            (self.shift, "Shift-"),
        ] {
            if held {
                out.push_str(prefix);
            }
        }
        let arrow = |plain, drawn| if written { plain } else { drawn };
        let named = match self.code {
            KeyCode::Char(' ') => "Space",
            KeyCode::Char(',') if written => "Comma",
            KeyCode::Char(letter) if self.ctrl && !written => {
                out.extend(letter.to_uppercase());
                return out;
            }
            KeyCode::Char(letter) => {
                out.push(letter);
                return out;
            }
            KeyCode::F(number) => return format!("{out}F{number}"),
            KeyCode::Enter => "Enter",
            KeyCode::Esc => "Esc",
            KeyCode::Tab => "Tab",
            KeyCode::BackTab => "Shift-Tab",
            KeyCode::Backspace => "Backspace",
            KeyCode::Delete => "Delete",
            KeyCode::Insert => "Insert",
            KeyCode::Home => "Home",
            KeyCode::End => "End",
            KeyCode::PageUp => "PgUp",
            KeyCode::PageDown => "PgDn",
            KeyCode::Up => arrow("Up", "↑"),
            KeyCode::Down => arrow("Down", "↓"),
            KeyCode::Left => arrow("Left", "←"),
            KeyCode::Right => arrow("Right", "→"),
            KeyCode::Menu => "Menu",
            _ => "?",
        };
        out.push_str(named);
        out
    }
}

fn joined(keys: &[Chord], written: bool) -> String {
    let together: Option<String> = keys.iter().map(|key| key.letter()).collect();
    if let Some(together) = together
        && (!written || parse(&together).as_deref() == Some(keys))
    {
        return together;
    }
    let names: Vec<String> = keys.iter().map(|key| key.name(written)).collect();
    names.join(" ")
}

pub fn shown(keys: &[Chord]) -> String {
    joined(keys, false)
}

fn named(token: &str) -> Option<Chord> {
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut rest = token;
    while let Some((modifier, after)) = rest.split_once('-')
        && !after.is_empty()
    {
        match modifier.to_ascii_lowercase().as_str() {
            "ctrl" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            _ => break,
        }
        rest = after;
    }
    let code = match rest.to_ascii_lowercase().as_str() {
        "enter" | "return" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "space" => KeyCode::Char(' '),
        "comma" => KeyCode::Char(','),
        "backspace" => KeyCode::Backspace,
        "delete" | "del" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pgup" | "pageup" => KeyCode::PageUp,
        "pgdn" | "pagedown" => KeyCode::PageDown,
        "up" | "↑" => KeyCode::Up,
        "down" | "↓" => KeyCode::Down,
        "left" | "←" => KeyCode::Left,
        "right" | "→" => KeyCode::Right,
        "menu" => KeyCode::Menu,
        lower => match lower.strip_prefix('f').and_then(|rest| rest.parse().ok()) {
            Some(number @ 1..=24) => KeyCode::F(number),
            _ => {
                let mut letters = rest.chars();
                match (letters.next(), letters.next()) {
                    (Some(letter), None) if !letter.is_control() => KeyCode::Char(letter),
                    _ => return None,
                }
            }
        },
    };
    Some(Chord::new(code, ctrl, alt, shift))
}

pub fn parse(text: &str) -> Option<Binding> {
    let mut keys = Binding::new();
    for token in text.split_whitespace() {
        if let Some(key) = named(token) {
            keys.push(key);
            continue;
        }
        let lower = token.to_ascii_lowercase();
        let modified = ["ctrl-", "alt-", "shift-"]
            .iter()
            .any(|modifier| lower.starts_with(modifier));
        if modified || token.chars().count() > 3 {
            return None;
        }
        keys.extend(
            token
                .chars()
                .map(|letter| Chord::new(KeyCode::Char(letter), false, false, false)),
        );
    }
    (!keys.is_empty() && keys.len() <= LONGEST).then_some(keys)
}

pub fn refused(keys: &[Chord]) -> Option<&'static str> {
    if let Some(first) = keys.first()
        && first.bare()
        && matches!(first.code, KeyCode::Char('1'..='9'))
    {
        return Some("Numbers are counts, so keys can’t start with 1 to 9.");
    }
    let kept = |key: &Chord| {
        key.code == KeyCode::Esc || key.ctrl && matches!(key.code, KeyCode::Char('c' | 'z' | 'l'))
    };
    keys.iter()
        .any(kept)
        .then_some("Esc, Ctrl-C, Ctrl-Z and Ctrl-L can’t be changed.")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Act(Action),
    Down,
    Up,
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
    ScrollDown,
    ScrollUp,
    Percent,
    ScreenTop,
    ScreenMiddle,
    ScreenBottom,
    LineTop,
    LineMiddle,
    LineBottom,
    Left,
    Right,
    LineStart,
    LineEnd,
    NextSection,
    PrevSection,
    PanelLeft,
    PanelDown,
    PanelUp,
    PanelRight,
    PanelNext,
    SearchNewer,
    SearchOlder,
    NextMatch,
    PrevMatch,
    Level(u8),
    Wider,
    Narrower,
    OpenLine,
    GoTab,
    Colon,
}

pub struct Entry {
    pub command: Command,
    pub id: &'static str,
    pub name: &'static str,
    pub short: &'static str,
    pub group: &'static str,
    usual: &'static [&'static str],
}

const fn entry(
    command: Command,
    id: &'static str,
    name: &'static str,
    short: &'static str,
    group: &'static str,
    usual: &'static [&'static str],
) -> Entry {
    Entry {
        command,
        id,
        name,
        short,
        group,
        usual,
    }
}

const fn act(
    action: Action,
    id: &'static str,
    name: &'static str,
    short: &'static str,
    group: &'static str,
    usual: &'static [&'static str],
) -> Entry {
    entry(Command::Act(action), id, name, short, group, usual)
}

const MOVE: &str = "Move";
const PANELS: &str = "Panels and buttons";
const FIND: &str = "Find";
const READ: &str = "Read";
const LOGS: &str = "Tabs and logs";
const PROGRAM: &str = "Program";

#[rustfmt::skip]
pub const COMMANDS: [Entry; 80] = [
    entry(Command::Down, "down", "Down one line", "down", MOVE, &["j", "Down"]),
    entry(Command::Up, "up", "Up one line", "up", MOVE, &["k", "Up"]),
    entry(Command::HalfDown, "half-page-down", "Half a page down", "half page down", MOVE, &["Ctrl-d"]),
    entry(Command::HalfUp, "half-page-up", "Half a page up", "half page up", MOVE, &["Ctrl-u"]),
    entry(Command::PageDown, "page-down", "A page down", "page down", MOVE, &["Ctrl-f", "PgDn", "Space"]),
    entry(Command::PageUp, "page-up", "A page up", "page up", MOVE, &["Ctrl-b", "PgUp"]),
    entry(Command::ScrollDown, "scroll-down", "Scroll down, keeping the line", "scroll down", MOVE, &["Ctrl-e"]),
    entry(Command::ScrollUp, "scroll-up", "Scroll up, keeping the line", "scroll up", MOVE, &["Ctrl-y"]),
    act(Action::Top, "first-line", "Go to the first line", "first line", MOVE, &["gg", "Home"]),
    act(Action::Bottom, "newest-line", "Go to the newest line", "newest line", MOVE, &["G", "End"]),
    entry(Command::Percent, "percent", "Go to a percentage", "percent", MOVE, &["%"]),
    entry(Command::ScreenTop, "screen-top", "Top line on screen", "screen top", MOVE, &["H"]),
    entry(Command::ScreenMiddle, "screen-middle", "Middle line on screen", "screen middle", MOVE, &["M"]),
    entry(Command::ScreenBottom, "screen-bottom", "Bottom line on screen", "screen bottom", MOVE, &["L"]),
    entry(Command::LineTop, "line-to-top", "Put this line at the top", "line to top", MOVE, &["zt"]),
    entry(Command::LineMiddle, "line-to-middle", "Put this line in the middle", "to middle", MOVE, &["zz"]),
    entry(Command::LineBottom, "line-to-bottom", "Put this line at the bottom", "to bottom", MOVE, &["zb"]),
    entry(Command::Left, "left", "Scroll left", "left", MOVE, &["h", "Left"]),
    entry(Command::Right, "right", "Scroll right", "right", MOVE, &["l", "Right"]),
    entry(Command::LineStart, "line-start", "Start of the line", "line start", MOVE, &["0", "^"]),
    entry(Command::LineEnd, "line-end", "End of the line", "line end", MOVE, &["$"]),
    act(Action::Follow, "follow", "Follow new lines", "follow", MOVE, &["F"]),
    act(Action::Menu, "right-click", "Right-click what’s in focus", "actions", PANELS, &[".", "Shift-F10", "Menu"]),
    entry(Command::NextSection, "next-section", "Next panel or button", "next", PANELS, &["Tab"]),
    entry(Command::PrevSection, "previous-section", "Previous panel or button", "previous", PANELS, &["Shift-Tab"]),
    entry(Command::PanelLeft, "panel-left", "Panel to the left", "left", PANELS, &["Ctrl-w h", "Ctrl-w Left"]),
    entry(Command::PanelDown, "panel-down", "Panel below", "down", PANELS, &["Ctrl-w j", "Ctrl-w Down"]),
    entry(Command::PanelUp, "panel-up", "Panel above", "up", PANELS, &["Ctrl-w k", "Ctrl-w Up"]),
    entry(Command::PanelRight, "panel-right", "Panel to the right", "right", PANELS, &["Ctrl-w l", "Ctrl-w Right"]),
    entry(Command::PanelNext, "panel-next", "Next panel", "next panel", PANELS, &["Ctrl-w w"]),
    entry(Command::SearchNewer, "search", "Search towards newer lines", "search", FIND, &["/"]),
    entry(Command::SearchOlder, "search-older", "Search towards older lines", "search older", FIND, &["?"]),
    entry(Command::NextMatch, "next-match", "Next match, the same way", "next match", FIND, &["n"]),
    entry(Command::PrevMatch, "previous-match", "Next match, the other way", "other way", FIND, &["N"]),
    act(Action::Older, "older-match", "Older match", "older match", FIND, &[]),
    act(Action::Newer, "newer-match", "Newer match", "newer match", FIND, &[]),
    act(Action::OnlyMatches, "only-matches", "Show only matches", "only matches", FIND, &["m"]),
    act(Action::ClearSearch, "clear-search", "Clear the search", "clear search", FIND, &[]),
    act(Action::Time, "time", "Choose a time range", "time", FIND, &["t"]),
    act(Action::ClearTime, "all-times", "Show all times", "all times", FIND, &[]),
    act(Action::Around, "around", "Lines around this one", "around", FIND, &["s"]),
    entry(Command::Wider, "wider", "More lines around it", "wider", FIND, &["+", "="]),
    entry(Command::Narrower, "narrower", "Fewer lines around it", "narrower", FIND, &["-"]),
    act(Action::Levels, "levels", "Choose levels", "levels", FIND, &["gl"]),
    entry(Command::Level(1), "level-1", "Show or hide Fatal", "level", FIND, &["g1"]),
    entry(Command::Level(2), "level-2", "Show or hide Error", "level", FIND, &["g2"]),
    entry(Command::Level(3), "level-3", "Show or hide Warn", "level", FIND, &["g3"]),
    entry(Command::Level(4), "level-4", "Show or hide Info", "level", FIND, &["g4"]),
    entry(Command::Level(5), "level-5", "Show or hide Debug", "level", FIND, &["g5"]),
    entry(Command::Level(0), "level-other", "Show or hide other lines", "level", FIND, &["g0"]),
    act(Action::AllLevels, "all-levels", "Show all levels", "all levels", FIND, &[]),
    act(Action::Files, "files", "Choose files", "files", FIND, &["f", "gf"]),
    act(Action::AllFiles, "all-files", "Show all files", "all files", FIND, &[]),
    entry(Command::OpenLine, "open-line", "Open the whole line", "open line", READ, &["Enter"]),
    act(Action::Select, "select", "Select lines", "select", READ, &["v", "V"]),
    act(Action::Copy, "copy", "Copy the message", "copy", READ, &["y"]),
    act(Action::CopyLine, "copy-line", "Copy the line as written", "copy line", READ, &["Y"]),
    act(Action::Details, "details", "Show or hide details", "details", READ, &["i"]),
    act(Action::Sidebar, "side-panel", "Show or hide the side panel", "side panel", READ, &["b"]),
    act(Action::Columns, "columns", "Show or hide columns", "columns", READ, &["gc"]),
    act(Action::AllColumns, "all-columns", "Show all columns", "all columns", READ, &[]),
    act(Action::Wrap, "wrap", "Wrap long lines", "wrap", READ, &["w"]),
    act(Action::Fields, "fields", "Show or hide fields", "fields", READ, &["x"]),
    act(Action::Utc, "utc", "Local time or UTC", "UTC", READ, &["u"]),
    act(Action::Open, "open", "Open logs", "open", LOGS, &["o"]),
    act(Action::Projects, "projects", "Saved projects", "projects", LOGS, &["p"]),
    act(Action::Save, "save", "Save this tab as a project", "save", LOGS, &["S"]),
    act(Action::NextTab, "next-tab", "Next tab", "next tab", LOGS, &["]"]),
    act(Action::PrevTab, "previous-tab", "Previous tab", "previous tab", LOGS, &["[", "gT"]),
    entry(Command::GoTab, "tab-number", "Tab by number, or the next", "tab", LOGS, &["gt"]),
    act(Action::CloseTab, "close-tab", "Close this tab", "close tab", LOGS, &["c"]),
    act(Action::Reconnect, "reconnect", "Reconnect to the server", "reconnect", LOGS, &["r"]),
    act(Action::Disconnect, "disconnect", "Disconnect from the server", "disconnect", LOGS, &["D"]),
    act(Action::LoadOlder, "load-older", "Load older lines", "older lines", LOGS, &["e"]),
    act(Action::LoadAll, "load-all", "Load whole logs", "whole logs", LOGS, &["A"]),
    entry(Command::Colon, "command-line", "Type a command", "command", PROGRAM, &[":"]),
    act(Action::Commands, "commands", "All commands", "commands", PROGRAM, &["Ctrl-p"]),
    act(Action::Help, "help", "Keys and mouse help", "help", PROGRAM, &["g?", "F1", "gh"]),
    act(Action::Keys, "change-keys", "Change key bindings", "keys", PROGRAM, &["gk"]),
    act(Action::Quit, "quit", "Quit", "quit", PROGRAM, &["q"]),
];

pub fn command_for(action: Action) -> Command {
    match action {
        Action::Search => Command::SearchNewer,
        action => Command::Act(action),
    }
}

fn position(command: Command) -> Option<usize> {
    COMMANDS.iter().position(|entry| entry.command == command)
}

fn always(code: KeyCode) -> Option<Command> {
    Some(match code {
        KeyCode::Up => Command::Up,
        KeyCode::Down => Command::Down,
        KeyCode::Left => Command::Left,
        KeyCode::Right => Command::Right,
        KeyCode::PageUp => Command::PageUp,
        KeyCode::PageDown => Command::PageDown,
        KeyCode::Home => Command::Act(Action::Top),
        KeyCode::End => Command::Act(Action::Bottom),
        KeyCode::F(1) => Command::Act(Action::Help),
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Run(Command),
    More,
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    bound: Vec<Vec<Binding>>,
}

impl Default for Keymap {
    fn default() -> Self {
        let bound = COMMANDS
            .iter()
            .map(|entry| entry.usual.iter().filter_map(|keys| parse(keys)).collect())
            .collect();
        Self { bound }
    }
}

impl Keymap {
    pub fn at(&self, at: usize) -> &[Binding] {
        self.bound.get(at).map_or(&[], Vec::as_slice)
    }

    pub fn keys(&self, command: Command) -> &[Binding] {
        position(command).map_or(&[], |at| self.at(at))
    }

    pub fn show(&self, command: Command) -> String {
        self.keys(command)
            .first()
            .map_or_else(String::new, |keys| shown(keys))
    }

    pub fn together(&self, commands: &[Command]) -> String {
        let shown: Vec<String> = commands
            .iter()
            .map(|&command| self.show(command))
            .filter(|shown| !shown.is_empty())
            .collect();
        shown.join(" ")
    }

    pub fn hint(&self, action: Action) -> String {
        let found = self.show(command_for(action));
        if found.is_empty() && action == Action::ClearSearch {
            return "Esc".into();
        }
        found
    }

    pub fn single(&self, command: Command) -> Option<Chord> {
        match self.keys(command).first().map(Vec::as_slice) {
            Some([key]) => Some(*key),
            _ => None,
        }
    }

    pub fn ends(&self, command: Command, key: Chord) -> bool {
        self.keys(command)
            .iter()
            .any(|keys| keys.last() == Some(&key))
    }

    pub fn changed(&self, at: usize) -> bool {
        self.at(at) != Self::default().at(at)
    }

    fn takes(&self, key: Chord) -> bool {
        self.bound
            .iter()
            .flatten()
            .any(|keys| keys.first() == Some(&key))
    }

    pub fn find(&self, typed: &[Chord], wanted: impl Fn(Command) -> bool) -> Step {
        let softened: Binding = typed
            .iter()
            .enumerate()
            .map(|(at, &key)| match key {
                key if at > 0 && key.ctrl => Chord::new(key.code, false, key.alt, false),
                key => key,
            })
            .collect();
        for typed in [typed, &softened] {
            let mut more = false;
            for (entry, bound) in COMMANDS.iter().zip(&self.bound) {
                if !wanted(entry.command) {
                    continue;
                }
                for keys in bound {
                    if keys == typed {
                        return Step::Run(entry.command);
                    }
                    more |= keys.starts_with(typed);
                }
            }
            if more {
                return Step::More;
            }
        }
        match typed {
            [key] if key.bare() && !self.takes(*key) => always(key.code)
                .filter(|command| wanted(*command))
                .map_or(Step::Nothing, Step::Run),
            _ => Step::Nothing,
        }
    }

    pub fn assign(&mut self, at: usize, keys: Binding, add: bool) -> Result<Vec<usize>, String> {
        if let Some(why) = refused(&keys) {
            return Err(why.into());
        }
        for (other, bound) in self.bound.iter().enumerate() {
            if other == at && !add {
                continue;
            }
            for held in bound.iter().filter(|held| **held != keys) {
                let (new, old, name) = (shown(&keys), shown(held), COMMANDS[other].name);
                if held.starts_with(&keys) {
                    return Err(format!(
                        "{new} can’t be used: {old} ({name}) starts with it."
                    ));
                }
                if keys.starts_with(held) {
                    return Err(format!(
                        "{new} can’t be used: it starts with {old} ({name})."
                    ));
                }
            }
        }
        let mut taken = Vec::new();
        for (other, bound) in self.bound.iter_mut().enumerate() {
            if other == at {
                continue;
            }
            let before = bound.len();
            bound.retain(|held| *held != keys);
            if bound.len() < before {
                taken.push(other);
            }
        }
        let Some(own) = self.bound.get_mut(at) else {
            return Ok(taken);
        };
        if !add {
            own.clear();
        }
        if !own.contains(&keys) {
            own.push(keys);
        }
        Ok(taken)
    }

    pub fn remove(&mut self, at: usize) {
        if let Some(own) = self.bound.get_mut(at) {
            own.clear();
        }
    }

    pub fn drop_last(&mut self, at: usize) -> Option<Binding> {
        self.bound.get_mut(at).and_then(Vec::pop)
    }

    pub fn restore(&mut self, at: usize) -> (Vec<usize>, Vec<String>) {
        let usual = Self::default().at(at).to_vec();
        self.remove(at);
        let (mut taken, mut problems) = (Vec::new(), Vec::new());
        for keys in usual {
            match self.assign(at, keys, true) {
                Ok(more) => taken.extend(more),
                Err(why) => problems.push(why),
            }
        }
        (taken, problems)
    }

    pub fn read(text: &str) -> (Self, Vec<String>) {
        let document = match Document::parse(text) {
            Ok(document) => document,
            Err(error) => return (Self::default(), vec![mistake(text, &error)]),
        };
        let mut problems = Vec::new();
        let mut entries = Vec::new();
        for (id, item) in document.as_table().iter() {
            let from = document.as_table().key(id).and_then(|key| key.span());
            let line = line_of(text, from.map_or(0, |span| span.start));
            let Some(at) = COMMANDS.iter().position(|entry| entry.id == id) else {
                problems.push(format!("line {line}: there’s no command called {id}."));
                continue;
            };
            let parts = match item {
                Item::Value(Value::String(one)) => Some(vec![one.value().as_str()]),
                Item::Value(Value::Array(many)) => many.iter().map(Value::as_str).collect(),
                _ => None,
            };
            let Some(parts) = parts else {
                problems.push(format!(
                    "line {line}: give {id} a key, or a list of keys in quotes."
                ));
                continue;
            };
            let mut keys = Vec::new();
            for part in parts.iter().filter(|part| !part.trim().is_empty()) {
                match parse(part) {
                    Some(found) => match refused(&found) {
                        Some(why) => problems.push(format!("line {line}: {why}")),
                        None => keys.push(found),
                    },
                    None => problems.push(format!("line {line}: {part} isn’t a key.")),
                }
            }
            if keys.is_empty() && parts.iter().any(|part| !part.trim().is_empty()) {
                continue;
            }
            entries.push((line, at, keys));
        }
        let mut map = Self::default();
        for &(_, at, _) in &entries {
            map.remove(at);
        }
        let named: Vec<usize> = entries.iter().map(|entry| entry.1).collect();
        let mut emptied = Vec::new();
        for (line, at, keys) in entries {
            let wanted = !keys.is_empty();
            for keys in keys {
                let new = shown(&keys);
                match map.assign(at, keys, true) {
                    Ok(taken) => {
                        for other in taken.into_iter().filter(|other| named.contains(other)) {
                            let (name, lost) = (COMMANDS[at].name, COMMANDS[other].name);
                            problems.push(format!(
                                "line {line}: {new} now does “{name}”, not “{lost}”."
                            ));
                        }
                    }
                    Err(why) => problems.push(format!("line {line}: {why}")),
                }
            }
            if wanted && map.at(at).is_empty() {
                emptied.push(at);
            }
        }
        for at in emptied {
            for keys in Self::default().at(at) {
                if !map.bound.iter().flatten().any(|held| held == keys) {
                    let _ = map.assign(at, keys.clone(), true);
                }
            }
        }
        (map, problems)
    }

    pub fn written(&self, old: &str) -> Result<String, String> {
        let (held, _) = Self::read(old);
        let mut document: DocumentMut = old.parse().map_err(|error| mistake(old, &error))?;
        let usual = Self::default();
        for (at, entry) in COMMANDS.iter().enumerate() {
            if self.at(at) == held.at(at) {
                continue;
            }
            if self.at(at) == usual.at(at) {
                forget(&mut document, entry.id);
            } else {
                set(&mut document, entry.id, self.at(at));
            }
        }
        let (again, _) = Self::read(&document.to_string());
        for (at, entry) in COMMANDS.iter().enumerate() {
            if self.at(at) != again.at(at) {
                set(&mut document, entry.id, self.at(at));
            }
        }
        Ok(document.to_string())
    }

    pub fn load(path: &Path) -> (Self, Vec<String>) {
        match fs::read_to_string(path) {
            Ok(text) => Self::read(&text),
            Err(error) if error.kind() == ErrorKind::NotFound => (Self::default(), Vec::new()),
            Err(error) => (Self::default(), vec![format!("it can’t be read: {error}.")]),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let failed = |error: io::Error| format!("{error}.");
        let old = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            Err(error) => return Err(failed(error)),
        };
        let new = self.written(&old)?;
        if new == old {
            return Ok(());
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let fresh = real.with_extension("toml.new");
        fs::write(&fresh, new).map_err(failed)?;
        fs::rename(&fresh, &real).map_err(failed)
    }
}

fn line_of(text: &str, at: usize) -> usize {
    1 + text.bytes().take(at).filter(|byte| *byte == b'\n').count()
}

fn mistake(text: &str, error: &TomlError) -> String {
    let line = line_of(text, error.span().map_or(0, |span| span.start));
    format!("line {line}: {}.", error.message().trim_end_matches('.'))
}

fn set(document: &mut DocumentMut, id: &str, keys: &[Binding]) {
    let list: Array = keys.iter().map(|keys| joined(keys, true)).collect();
    match document.get_mut(id) {
        Some(Item::Value(held)) => {
            let mut fresh = Value::Array(list);
            *fresh.decor_mut() = held.decor().clone();
            *held = fresh;
        }
        _ => {
            document.insert(id, value(list));
        }
    }
}

fn forget(document: &mut DocumentMut, id: &str) {
    let ids: Vec<String> = document.iter().map(|(id, _)| id.to_string()).collect();
    let Some(at) = ids.iter().position(|held| held == id) else {
        return;
    };
    let above = document
        .key(id)
        .and_then(|key| key.leaf_decor().prefix())
        .and_then(|prefix| prefix.as_str())
        .unwrap_or_default()
        .to_string();
    document.remove(id);
    if above.trim().is_empty() {
        return;
    }
    if let Some(mut next) = ids.get(at + 1).and_then(|next| document.key_mut(next)) {
        let prefix = next
            .leaf_decor()
            .prefix()
            .and_then(|prefix| prefix.as_str());
        let joined = above + prefix.unwrap_or_default();
        next.leaf_decor_mut().set_prefix(joined);
    } else {
        let joined = above + document.trailing().as_str().unwrap_or_default();
        document.set_trailing(joined);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(text: &str) -> Binding {
        parse(text).unwrap()
    }

    fn at(id: &str) -> usize {
        COMMANDS.iter().position(|entry| entry.id == id).unwrap()
    }

    #[test]
    fn the_usual_keys_are_written_readably_and_never_clash() {
        let usual = Keymap::default();
        let mut rebuilt = Keymap::default();
        (0..COMMANDS.len()).for_each(|at| rebuilt.remove(at));
        for (at, entry) in COMMANDS.iter().enumerate() {
            assert_eq!(usual.at(at).len(), entry.usual.len(), "{}", entry.id);
            for held in usual.at(at) {
                assert_eq!(rebuilt.assign(at, held.clone(), true), Ok(Vec::new()));
                assert_eq!(&keys(&joined(held, true)), held);
                assert_eq!(&keys(&joined(held, false)), held);
            }
        }
        assert_eq!(rebuilt, usual);
    }

    #[test]
    fn key_names_read_back() {
        assert_eq!(shown(&keys("Ctrl-d")), "Ctrl-D");
        assert_eq!(shown(&keys("ctrl-w Left")), "Ctrl-W ←");
        assert_eq!(shown(&keys("g g")), "gg");
        assert_eq!(keys("Shift-Tab")[0].code, KeyCode::BackTab);
        assert_eq!(keys("Shift-a"), keys("A"));
        assert_eq!(keys("f10")[0].code, KeyCode::F(10));
        assert_eq!(keys("-")[0].code, KeyCode::Char('-'));
        assert_eq!(keys("Ctrl--")[0].code, KeyCode::Char('-'));
        assert_eq!(keys("F14")[0].code, KeyCode::Menu);
        assert_eq!(joined(&keys("U p"), true), "U p");
        assert_eq!(parse("Pgdown"), None);
        assert_eq!(parse("Ctrl-ww"), None);
        assert_eq!(parse(""), None);
        assert!(refused(&keys("5j")).is_some());
        assert!(refused(&keys("Ctrl-c")).is_some());
        assert!(refused(&keys("g1")).is_none());
    }

    #[test]
    fn sequences_wait_for_the_rest_and_arrows_always_move() {
        let mut map = Keymap::default();
        let all = |_| true;
        assert_eq!(map.find(&keys("g"), all), Step::More);
        assert_eq!(
            map.find(&keys("gg"), all),
            Step::Run(Command::Act(Action::Top))
        );
        assert_eq!(
            map.find(&keys("Ctrl-w Ctrl-w"), all),
            Step::Run(Command::PanelNext)
        );
        assert_eq!(map.find(&keys("g"), |c| c == Command::Down), Step::Nothing);
        assert_eq!(map.find(&keys("Q"), all), Step::Nothing);
        map.remove(at("down"));
        assert_eq!(map.find(&keys("j"), all), Step::Nothing);
        assert_eq!(map.find(&keys("Down"), all), Step::Run(Command::Down));
    }

    #[test]
    fn a_keys_file_changes_only_what_it_names() {
        let file = "# mine\ndown = [\"n\", \"Down\"]\nnext-match = \"j\"\n\ncopy = []\nquit = \"g\"\nfly = \"f\"\nwrap = \"7\"\nfields = 3\n";
        let (map, problems) = Keymap::read(file);
        assert_eq!(map.at(at("down")), [keys("n"), keys("Down")]);
        assert_eq!(map.at(at("next-match")), [keys("j")]);
        assert!(map.at(at("copy")).is_empty());
        assert_eq!(map.at(at("quit")), [keys("q")]);
        assert_eq!(map.at(at("wrap")), [keys("w")]);
        assert_eq!(map.at(at("fields")), [keys("x")]);
        assert_eq!(map.at(at("up")), [keys("k"), keys("Up")]);
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(problems[0].contains("line 7: there’s no command called fly"));
        assert!(problems[1].contains("1 to 9"));
        assert!(problems[2].contains("give fields a key"));
        assert!(problems[3].contains("starts with it"));
        let (map, problems) = Keymap::read("up = [\"k\"]\ndown = [\n");
        assert_eq!(map, Keymap::default());
        assert!(problems[0].starts_with("line "), "{problems:?}");
        assert!(map.written("down = [\n").is_err());
    }

    #[test]
    fn saving_keeps_comments_and_writes_only_changed_keys() {
        let old = "# mine\nwrap = \"zw\" # fold\nup = [\"k\", \"Up\"]\n# end\n";
        let (mut map, problems) = Keymap::read(old);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(map.written(old).unwrap(), old);
        assert_eq!(map.assign(at("copy"), keys("C"), false), Ok(Vec::new()));
        assert_eq!(map.assign(at("wrap"), keys("W"), false), Ok(Vec::new()));
        assert_eq!(
            map.assign(at("files"), keys("x"), true),
            Ok(vec![at("fields")])
        );
        let new = map.written(old).unwrap();
        assert_eq!(
            new,
            "# mine\nwrap = [\"W\"] # fold\nup = [\"k\", \"Up\"]\nfiles = [\"f\", \"gf\", \"x\"]\ncopy = [\"C\"]\nfields = []\n# end\n"
        );
        assert_eq!(Keymap::read(&new).0, map);
        assert!(map.assign(at("copy"), keys("g"), true).is_err());
        for id in ["files", "fields", "copy", "wrap"] {
            map.restore(at(id));
        }
        assert_eq!(
            map.written(&new).unwrap(),
            "# mine\nup = [\"k\", \"Up\"]\n# end\n"
        );
    }

    #[test]
    fn replacing_the_keys_ignores_clashes_with_the_old_ones() {
        let mut map = Keymap::default();
        assert_eq!(
            map.assign(at("levels"), keys("g l l"), false),
            Ok(Vec::new())
        );
        assert!(map.assign(at("levels"), keys("gl"), true).is_err());
        assert_eq!(map.assign(at("levels"), keys("gl"), false), Ok(Vec::new()));
    }

    #[test]
    fn the_example_in_the_readme_reads_cleanly() {
        let readme = include_str!("../../README.md");
        let (_, after) = readme.split_once("```toml\n").unwrap();
        let (example, _) = after.split_once("```").unwrap();
        let (map, problems) = Keymap::read(example);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(map.at(at("save")), [keys("Ctrl-s")]);
        assert!(map.at(at("fields")).is_empty());
    }
}
