use std::{env, path::Path};

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::Rect,
    style::Style,
    text::{Line as Shown, Span},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::action::Action,
    app::{App, Modal},
    input::hit::{Button, Spot},
    input::keymap::{self, Binding, COMMANDS, Chord, Command, Keymap, LONGEST, Step},
    input::keys::{in_a_list, list_delta, step_in},
    ui::popups::{centered, item_line, popup, row_at},
    ui::rows::{fit_short, tail},
    ui::strip::Strip,
    ui::theme::{accent, bad, bold, dim},
};

pub struct Capture {
    pub adding: bool,
    pub keys: Binding,
}

pub struct Note {
    pub text: String,
    pub bad: bool,
}

#[derive(Default)]
pub struct Editor {
    pub at: usize,
    pub top: usize,
    pub capture: Option<Capture>,
    pub sure: bool,
    pub note: Option<Note>,
}

#[derive(Clone, Copy)]
enum Line {
    Group(&'static str),
    Command(usize),
}

fn lines() -> Vec<Line> {
    let mut out = Vec::new();
    let mut group = "";
    for (at, entry) in COMMANDS.iter().enumerate() {
        if entry.group != group {
            group = entry.group;
            out.push(Line::Group(group));
        }
        out.push(Line::Command(at));
    }
    out
}

fn names(commands: &[usize]) -> String {
    let names: Vec<&str> = commands.iter().map(|&at| COMMANDS[at].name).collect();
    format!("“{}”", names.join("” and “"))
}

fn listed(keys: &Keymap, at: usize) -> String {
    let all: Vec<String> = keys.at(at).iter().map(|keys| keymap::shown(keys)).collect();
    if all.is_empty() {
        "none".into()
    } else {
        all.join("   ")
    }
}

fn short_path(path: &Path) -> String {
    let home = env::var_os("HOME").filter(|home| !home.is_empty());
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(below) => format!("~/{}", below.display()),
        None => path.display().to_string(),
    }
}

impl App {
    pub fn edit_keys(&mut self) {
        self.button = None;
        self.choice = None;
        self.count = None;
        self.forget_keys();
        let mut editor = Editor::default();
        if let Some(file) = self.keys_file.as_deref().filter(|file| file.exists()) {
            let (keys, problems) = Keymap::load(file);
            self.keys = keys;
            editor.note = problems.first().map(|problem| Note {
                text: format!("keybindings.toml, {problem}"),
                bad: true,
            });
        }
        self.modal = Some(Modal::Keys(editor));
    }

    fn editor(&mut self) -> Option<&mut Editor> {
        match &mut self.modal {
            Some(Modal::Keys(editor)) => Some(editor),
            _ => None,
        }
    }

    pub fn editor_key(&mut self, key: KeyEvent) {
        if self.editor().is_some_and(|editor| editor.capture.is_some()) {
            return self.capture_key(key);
        }
        match key.code {
            KeyCode::Tab => return self.popup_tab(true),
            KeyCode::BackTab => return self.popup_tab(false),
            _ => {}
        }
        if self.choice_key(key) {
            return;
        }
        let held = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let button = match key.code {
            _ if held => None,
            KeyCode::Enter => Some(Button::Change),
            KeyCode::Char('a') => Some(Button::Add),
            KeyCode::Char('x') | KeyCode::Delete => Some(Button::Remove),
            KeyCode::Char('r') => Some(Button::Reset),
            KeyCode::Char('R') => Some(Button::ResetAll),
            KeyCode::Esc => Some(Button::Close),
            _ => None,
        };
        if let Some(button) = button {
            self.forget_keys();
            return self.editor_click(Spot::Button(button), false);
        }
        let wanted = |command| in_a_list(command) || command == Command::Act(Action::Quit);
        let command = match self.take_keys(key, wanted) {
            Step::More => return,
            Step::Run(command) => Some(command),
            Step::Nothing => None,
        };
        if command == Some(Command::Act(Action::Quit)) {
            return self.modal = None;
        }
        let page = isize::try_from(self.height.saturating_sub(8).max(1)).unwrap_or(1);
        let delta = list_delta(key, command, page);
        if delta != 0
            && let Some(editor) = self.editor()
        {
            editor.at = step_in(editor.at, delta, COMMANDS.len());
            (editor.sure, editor.note) = (false, None);
        }
    }

    fn capture_key(&mut self, key: KeyEvent) {
        let chord = Chord::of(key);
        let Some(editor) = self.editor() else {
            return;
        };
        let Some(capture) = &mut editor.capture else {
            return;
        };
        let typed = !capture.keys.is_empty();
        match key.code {
            KeyCode::Esc if chord.bare() => editor.capture = None,
            KeyCode::Enter if chord.bare() && typed => self.keep_capture(),
            KeyCode::Backspace if chord.bare() && typed => {
                capture.keys.pop();
            }
            _ if chord.writable() && capture.keys.len() < LONGEST => capture.keys.push(chord),
            _ => {}
        }
    }

    pub fn editor_click(&mut self, spot: Spot, double: bool) {
        let Some(editor) = self.editor() else {
            return;
        };
        if spot != Spot::Button(Button::ResetAll) {
            editor.sure = false;
        }
        match spot {
            Spot::Item(at) => {
                (editor.at, editor.capture, editor.note) = (at, None, None);
                if double {
                    self.start_capture(false);
                }
            }
            Spot::Button(Button::Change) => self.start_capture(false),
            Spot::Button(Button::Add) => self.start_capture(true),
            Spot::Button(Button::Remove) => self.remove_key(),
            Spot::Button(Button::Reset) => self.reset_key(),
            Spot::Button(Button::ResetAll) => self.reset_keys(),
            Spot::Button(Button::Save) => self.keep_capture(),
            Spot::Button(Button::Cancel) => {
                editor.capture = None;
                self.choice = None;
            }
            Spot::Button(Button::Close) => self.modal = None,
            _ => {}
        }
    }

    fn start_capture(&mut self, adding: bool) {
        self.choice = None;
        if let Some(editor) = self.editor() {
            editor.note = None;
            editor.capture = Some(Capture {
                adding,
                keys: Binding::new(),
            });
        }
    }

    fn keep_capture(&mut self) {
        self.choice = None;
        let Some(editor) = self.editor() else {
            return;
        };
        let at = editor.at;
        let Some(capture) = editor.capture.take() else {
            return;
        };
        if capture.keys.is_empty() {
            return;
        }
        let new = keymap::shown(&capture.keys);
        match self.keys.assign(at, capture.keys, capture.adding) {
            Ok(taken) => {
                let mut done = format!("{new} now does “{}”.", COMMANDS[at].name);
                if !taken.is_empty() {
                    done.pop();
                    done.push_str(&format!(" instead of {}.", names(&taken)));
                }
                self.save_keys(done);
            }
            Err(why) => self.key_note(why, true),
        }
    }

    fn remove_key(&mut self) {
        let Some(at) = self.editor().map(|editor| editor.at) else {
            return;
        };
        let name = COMMANDS[at].name;
        match self.keys.drop_last(at) {
            Some(gone) => {
                let gone = keymap::shown(&gone);
                self.save_keys(format!("{gone} no longer does “{name}”."));
            }
            None => self.key_note(format!("“{name}” has no key to remove."), false),
        }
    }

    fn reset_key(&mut self) {
        let Some(at) = self.editor().map(|editor| editor.at) else {
            return;
        };
        if !self.keys.changed(at) {
            let done = format!("“{}” already has its usual keys.", COMMANDS[at].name);
            return self.key_note(done, false);
        }
        let (taken, problems) = self.keys.restore(at);
        let mut done = format!(
            "“{}” is back to {}.",
            COMMANDS[at].name,
            listed(&self.keys, at)
        );
        if !taken.is_empty() {
            done.push_str(&format!(" Taken back from {}.", names(&taken)));
        }
        for problem in problems {
            done.push(' ');
            done.push_str(&problem);
        }
        self.save_keys(done);
    }

    fn reset_keys(&mut self) {
        let Some(editor) = self.editor() else {
            return;
        };
        if !editor.sure {
            editor.sure = true;
            return self.key_note(
                "Press R or Reset all again to put every key back.".into(),
                false,
            );
        }
        editor.sure = false;
        self.keys = Keymap::default();
        self.save_keys("Every key is back to its default.".into());
    }

    fn key_note(&mut self, text: String, bad: bool) {
        if let Some(editor) = self.editor() {
            editor.note = Some(Note { text, bad });
        }
    }

    fn save_keys(&mut self, done: String) {
        let failed = self
            .keys_file
            .as_deref()
            .and_then(|file| self.keys.save(file).err());
        match failed {
            Some(why) => self.key_note(format!("Changed, but not saved: {why}"), true),
            None => self.key_note(done, false),
        }
    }
}

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect, editor: &mut Editor) {
    let spot = centered(area, 76, area.height.saturating_sub(2));
    let inside = popup(frame, app, spot, "Key bindings", true);
    if inside.height < 4 {
        return;
    }
    let footer = if inside.height >= 8 { 4 } else { 2 };
    let room = usize::from(inside.height - footer);
    let lines = lines();
    let chosen = lines
        .iter()
        .position(|line| matches!(line, Line::Command(at) if *at == editor.at))
        .unwrap_or(0);
    editor.top = editor.top.min(chosen.saturating_sub(1));
    if chosen >= editor.top + room {
        editor.top = chosen + 1 - room;
    }
    editor.top = editor.top.min(lines.len().saturating_sub(room));
    for (row, line) in lines.iter().skip(editor.top).take(room).enumerate() {
        let at = row_at(inside, row);
        match *line {
            Line::Group(name) => frame.render_widget(Shown::styled(name, bold()), at),
            Line::Command(command) => {
                let mark = if app.keys.changed(command) {
                    Span::styled("• ", accent())
                } else {
                    Span::raw("  ")
                };
                let left = vec![mark, Span::raw(COMMANDS[command].name)];
                let right = listed(&app.keys, command);
                item_line(frame, app, at, command, command == editor.at, left, &right);
            }
        }
    }
    let width = usize::from(inside.width);
    let name = COMMANDS.get(editor.at).map_or("", |entry| entry.name);
    let below = |up: u16| row_at(inside, usize::from(inside.height - up));
    let told = match (&editor.capture, &editor.note) {
        (Some(capture), _) => {
            let which = if capture.adding { "Another" } else { "New" };
            let typed = keymap::shown(&capture.keys);
            Shown::from(vec![
                Span::raw(format!("{which} key for “{name}”: ")),
                Span::styled(format!("{typed}▏"), accent()),
            ])
        }
        (None, Some(note)) => Shown::styled(
            fit_short(&note.text, width),
            if note.bad { bad() } else { accent() },
        ),
        (None, None) => Shown::styled(
            fit_short(
                "Enter change  a add  x remove  r default  R reset all  • changed",
                width,
            ),
            dim(),
        ),
    };
    frame.render_widget(told, below(if footer == 4 { 3 } else { 2 }));
    let held = app.choice.clone();
    let mut strip = Strip::new(
        below(if footer == 4 { 2 } else { 1 }),
        &mut app.hits,
        app.hover.as_ref(),
    )
    .holding(held.as_ref());
    let buttons: &[(&str, Button, bool)] = if let Some(capture) = &editor.capture {
        &[
            ("Save", Button::Save, !capture.keys.is_empty()),
            ("Cancel", Button::Cancel, false),
        ]
    } else {
        &[
            ("Change", Button::Change, false),
            ("Add", Button::Add, false),
            ("Remove", Button::Remove, false),
            ("Default", Button::Reset, false),
            ("Reset all", Button::ResetAll, editor.sure),
            ("Done", Button::Close, false),
        ]
    };
    for &(label, button, on) in buttons {
        strip.button(label, on, Spot::Button(button));
        strip.gap(1);
    }
    if editor.capture.is_some() {
        strip.text(" Enter saves, Esc cancels", dim());
    }
    strip.render(frame);
    if footer == 4
        && let Some(file) = app.keys_file.as_deref()
    {
        let lead = "Saved in ";
        let path = short_path(file);
        let room = width.saturating_sub(lead.width());
        let path = if path.width() > room {
            format!("…{}", tail(&path, room.saturating_sub(1)))
        } else {
            path
        };
        frame.render_widget(
            Shown::from(vec![
                Span::styled(lead, dim()),
                Span::styled(path, Style::new()),
            ]),
            below(1),
        );
    }
}
