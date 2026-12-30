use pulse_core::{Answer, Question};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::{
    app::action::{self, Action},
    app::command,
    app::open,
    app::{App, Focus, Modal, Prompt, Screen, file_rows, level_rows},
    input::Input,
    input::hit::Spot,
    input::keymap::{Chord, Command, Step},
    input::ring::{Stop, Zone},
    ui::rows::{Column, Columns},
};

const SIDEWAYS: usize = 8;
const MOST: usize = 1_000_000;
const FAR: isize = isize::MAX / 4;

pub fn step_in(at: usize, delta: isize, count: usize) -> usize {
    at.saturating_add_signed(delta).min(count.saturating_sub(1))
}

fn signed(count: usize) -> isize {
    count.min(FAR as usize) as isize
}

fn controlled(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
}

pub fn in_a_list(command: Command) -> bool {
    matches!(
        command,
        Command::Down
            | Command::Up
            | Command::HalfDown
            | Command::HalfUp
            | Command::PageDown
            | Command::PageUp
            | Command::Act(Action::Top | Action::Bottom)
    )
}

pub fn on_home(command: Command) -> bool {
    matches!(
        command,
        Command::Down
            | Command::Up
            | Command::Colon
            | Command::NextSection
            | Command::PrevSection
            | Command::Act(
                Action::Top
                    | Action::Bottom
                    | Action::Open
                    | Action::Help
                    | Action::Keys
                    | Action::Quit
            )
    )
}

pub fn list_delta(key: KeyEvent, command: Option<Command>, page: isize) -> isize {
    let half = (page / 2).max(1);
    match key.code {
        KeyCode::Down => return 1,
        KeyCode::Up => return -1,
        KeyCode::PageDown => return page,
        KeyCode::PageUp => return -page,
        KeyCode::Home => return -FAR,
        KeyCode::End => return FAR,
        KeyCode::Char('n') if controlled(key) => return 1,
        KeyCode::Char('p') if controlled(key) => return -1,
        _ => {}
    }
    match command {
        Some(Command::Down) => 1,
        Some(Command::Up) => -1,
        Some(Command::HalfDown) => half,
        Some(Command::HalfUp) => -half,
        Some(Command::PageDown) => page,
        Some(Command::PageUp) => -page,
        Some(Command::Act(Action::Top)) => -FAR,
        Some(Command::Act(Action::Bottom)) => FAR,
        _ => 0,
    }
}

impl App {
    pub fn key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        if controlled(key) {
            match key.code {
                KeyCode::Char('c') => return self.quit = true,
                KeyCode::Char('z') => return self.suspend = true,
                KeyCode::Char('l') => return self.redraw = true,
                _ => {}
            }
        }
        if !self.questions.is_empty() {
            self.question_key(key);
        } else if self.modal.is_some() {
            self.count = None;
            self.modal_key(key);
            if self.modal.is_none() {
                self.forget_keys();
            }
        } else if key.code == KeyCode::Esc && self.cancel_opening() {
            self.say("Stopped.");
        } else {
            match self.screen {
                Screen::Home if self.busy().is_some() => {}
                Screen::Home => self.home_key(key),
                Screen::Logs => self.logs_key(key),
            }
        }
    }

    pub fn push_count(&mut self, digit: char) {
        let digit = digit.to_digit(10).unwrap_or(0) as usize;
        let count = self.count.unwrap_or(0).saturating_mul(10);
        self.count = Some(count.saturating_add(digit).min(MOST));
    }

    pub fn take_keys(&mut self, key: KeyEvent, wanted: impl Fn(Command) -> bool) -> Step {
        self.pending.push(Chord::of(key));
        let step = self.keys.find(&self.pending, wanted);
        if step != Step::More {
            self.pending.clear();
        }
        step
    }

    pub fn command_of(&self, key: KeyEvent, wanted: impl Fn(Command) -> bool) -> Option<Command> {
        match self.keys.find(&[Chord::of(key)], wanted) {
            Step::Run(command) => Some(command),
            _ => None,
        }
    }

    fn question_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Tab => return self.popup_tab(true),
            KeyCode::BackTab => return self.popup_tab(false),
            _ => {}
        }
        if self.choice_key(key) {
            return;
        }
        let trust = matches!(
            self.questions.front(),
            Some((_, Question::TrustServer { .. }))
        );
        match key.code {
            KeyCode::Esc => self.answer(Answer::Cancel),
            KeyCode::Char('y' | 'Y') if trust => self.answer(Answer::Trust),
            KeyCode::Char('n' | 'N') if trust => self.answer(Answer::Cancel),
            KeyCode::Enter if !trust => self.submit_secret(),
            _ if !trust => {
                self.secret.key(key);
            }
            _ => {}
        }
    }

    fn modal_key(&mut self, key: KeyEvent) {
        if let Some(Modal::Prompt { .. }) = self.modal {
            return self.prompt_key(key);
        }
        if let Some(Modal::Keys(_)) = self.modal {
            return self.editor_key(key);
        }
        match key.code {
            KeyCode::Tab => return self.popup_tab(true),
            KeyCode::BackTab => return self.popup_tab(false),
            _ => {}
        }
        if self.choice_key(key) {
            return;
        }
        match self.modal {
            Some(Modal::Menu { .. }) => self.menu_key(key),
            Some(Modal::Palette { .. }) => self.palette_key(key),
            Some(Modal::Time { .. }) => self.time_key(key),
            Some(Modal::Browse(_)) => self.browse_key(key),
            _ => self.popup_key(key),
        }
    }

    fn menu_key(&mut self, key: KeyEvent) {
        let fixed = matches!(key.code, KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Esc);
        let command = if fixed {
            self.pending.clear();
            None
        } else {
            let wanted = |command| {
                in_a_list(command)
                    || matches!(
                        command,
                        Command::Left | Command::Right | Command::Act(Action::Menu | Action::Quit)
                    )
            };
            match self.take_keys(key, wanted) {
                Step::More => return,
                Step::Run(command) => Some(command),
                Step::Nothing => None,
            }
        };
        let Some(Modal::Menu { at, items, .. }) = &mut self.modal else {
            return;
        };
        let count = items.len().max(1);
        match list_delta(key, command, signed(count)) {
            0 => {}
            1 => return *at = (*at + 1) % count,
            -1 => return *at = (*at + count - 1) % count,
            delta => return *at = step_in(*at, delta, count),
        }
        let picked = match (key.code, command) {
            (KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right, _)
            | (_, Some(Command::Right)) => items.get(*at),
            (KeyCode::Esc | KeyCode::Left, _)
            | (_, Some(Command::Left | Command::Act(Action::Menu | Action::Quit))) => {
                self.modal = None;
                return;
            }
            _ => {
                let chord = Some(Chord::of(key));
                items.iter().find(|held| held.chord == chord)
            }
        };
        if let Some(picked) = picked.map(|held| held.item.clone()) {
            self.run_item(picked);
        }
    }

    fn palette_key(&mut self, key: KeyEvent) {
        let control = controlled(key);
        let Some(Modal::Palette { input, at }) = &mut self.modal else {
            return;
        };
        let count = action::matching(input.text()).len();
        match key.code {
            KeyCode::Down => *at = (*at + 1) % count.max(1),
            KeyCode::Char('n') if control => *at = (*at + 1) % count.max(1),
            KeyCode::Up => *at = (*at + count.saturating_sub(1)) % count.max(1),
            KeyCode::Char('p') if control => *at = (*at + count.saturating_sub(1)) % count.max(1),
            KeyCode::PageDown => *at = step_in(*at, 8, count),
            KeyCode::PageUp => *at = step_in(*at, -8, count),
            KeyCode::Esc => self.modal = None,
            KeyCode::Enter => {
                let picked = action::matching(input.text()).get(*at).copied();
                self.modal = None;
                if let Some(picked) = picked {
                    self.act(picked);
                }
            }
            _ => {
                if input.key(key) {
                    *at = 0;
                }
            }
        }
    }

    fn time_key(&mut self, key: KeyEvent) {
        let control = controlled(key);
        let Some(Modal::Time { at, input }) = &mut self.modal else {
            return;
        };
        let count = crate::app::act::PRESETS.len();
        let typing = !input.text().trim().is_empty();
        match key.code {
            KeyCode::Down => *at = (*at + 1) % count,
            KeyCode::Char('n') if control => *at = (*at + 1) % count,
            KeyCode::Up => *at = (*at + count - 1) % count,
            KeyCode::Char('p') if control => *at = (*at + count - 1) % count,
            KeyCode::Enter if typing => {
                let typed = input.take();
                self.modal = None;
                self.time_range(&typed);
            }
            KeyCode::Enter => {
                let at = *at;
                self.preset(at);
            }
            KeyCode::Esc if typing => *input = Input::default(),
            KeyCode::Esc => self.modal = None,
            _ => {
                input.key(key);
            }
        }
    }

    fn browse_key(&mut self, key: KeyEvent) {
        let control = controlled(key);
        let Some(Modal::Browse(browser)) = &mut self.modal else {
            return;
        };
        let empty = browser.input.text().is_empty();
        match key.code {
            KeyCode::Char('a') if control => browser.tick_all(),
            KeyCode::Down => browser.step(1),
            KeyCode::Char('n') if control => browser.step(1),
            KeyCode::Up => browser.step(-1),
            KeyCode::Char('p') if control => browser.step(-1),
            KeyCode::PageDown => browser.step(10),
            KeyCode::PageUp => browser.step(-10),
            KeyCode::Enter => self.browse_activate(),
            KeyCode::Right if empty => {
                let folder = browser
                    .current()
                    .is_some_and(|entry| matches!(entry.kind, crate::app::browse::Kind::Folder));
                if folder {
                    self.browse_activate();
                }
            }
            KeyCode::Left | KeyCode::Backspace if empty => self.browse_up(),
            KeyCode::Char(' ') if empty => {
                let at = browser.at;
                browser.tick(at);
                browser.step(1);
            }
            KeyCode::Esc if !empty => {
                browser.input = Input::default();
                browser.at = 0;
            }
            KeyCode::Esc => self.modal = None,
            _ => {
                let before = browser.input.text().len();
                browser.input.key(key);
                if browser.input.text().len() != before {
                    browser.at = 0;
                }
            }
        }
    }

    fn prompt_key(&mut self, key: KeyEvent) {
        let control = controlled(key);
        let Some(Modal::Prompt { kind, input }) = &mut self.modal else {
            return;
        };
        let searching = matches!(kind, Prompt::Search { .. });
        let command = matches!(kind, Prompt::Command);
        match key.code {
            KeyCode::Esc if searching => self.drop_search(),
            KeyCode::Esc => self.modal = None,
            KeyCode::Backspace if command && input.text().is_empty() => self.modal = None,
            KeyCode::Tab | KeyCode::BackTab if searching => {
                self.keep_search();
                self.button = Some(Stop {
                    zone: Zone::Tools,
                    spot: Spot::SearchBox,
                });
                self.tab_step(key.code == KeyCode::Tab);
            }
            KeyCode::Tab if command => {
                if let Some(done) = command::completed(input.text()) {
                    input.set(done);
                }
            }
            KeyCode::Tab | KeyCode::BackTab => {}
            KeyCode::Char('r') if control && searching => self.flip_search(true),
            KeyCode::Char('t') if control && searching => self.flip_search(false),
            KeyCode::Up if searching => self.step_match(false),
            KeyCode::Down if searching => self.step_match(true),
            KeyCode::Enter => self.submit(),
            _ => {
                let before = input.text().to_string();
                input.key(key);
                if searching && input.text() != before {
                    self.try_search();
                }
            }
        }
    }

    pub fn submit(&mut self) {
        if self.typing_search() {
            return self.keep_search();
        }
        let Some(Modal::Prompt { kind, mut input }) = self.modal.take() else {
            return;
        };
        let typed = input.take();
        self.notice = None;
        match kind {
            Prompt::Search { .. } => {}
            Prompt::SaveAs => self.save_as(&typed),
            Prompt::Command => self.command(&typed),
        }
    }

    pub fn prompt(&mut self, kind: Prompt) {
        let Some(tab) = self.tab() else {
            return;
        };
        let text = match kind {
            Prompt::Search { .. } => return self.start_search(false, false),
            Prompt::Command => return self.command_line(),
            Prompt::SaveAs if tab.title.ends_with('/') => tab.title.trim_end_matches('/').into(),
            Prompt::SaveAs => tab.title.clone(),
        };
        self.modal = Some(Modal::Prompt {
            kind,
            input: Input::new(text),
        });
    }

    fn popup_key(&mut self, key: KeyEvent) {
        let page = signed(self.height.saturating_sub(4).max(1));
        let code = key.code;
        if let KeyCode::Char(digit @ '0'..='5') = code
            && matches!(self.modal, Some(Modal::Levels { .. }))
        {
            self.pending.clear();
            return self.toggle_digit(digit);
        }
        if let KeyCode::Char(digit @ '1'..='4') = code
            && matches!(self.modal, Some(Modal::Columns { .. }))
        {
            self.pending.clear();
            return self.toggle_column(digit as usize - '1' as usize);
        }
        let own = !controlled(key)
            && match self.modal {
                Some(
                    Modal::Levels { .. }
                    | Modal::Files { .. }
                    | Modal::Columns { .. }
                    | Modal::Pick { .. },
                ) => matches!(code, KeyCode::Char(' ' | 'a') | KeyCode::Enter),
                Some(Modal::Help { .. }) => matches!(code, KeyCode::Enter | KeyCode::Char('?')),
                Some(Modal::Detail { .. }) => {
                    matches!(code, KeyCode::Char('y' | 'r' | 'Y') | KeyCode::Enter)
                }
                Some(Modal::Forget { .. }) => true,
                _ => false,
            };
        let command = if own || code == KeyCode::Esc {
            self.pending.clear();
            None
        } else {
            let wanted = |command| {
                in_a_list(command)
                    || matches!(
                        command,
                        Command::Act(
                            Action::Menu
                                | Action::Quit
                                | Action::Help
                                | Action::Keys
                                | Action::Copy
                                | Action::CopyLine
                        )
                    )
            };
            match self.take_keys(key, wanted) {
                Step::More => return,
                Step::Run(command) => Some(command),
                Step::Nothing => None,
            }
        };
        if command == Some(Command::Act(Action::Menu)) {
            return self.popup_menu();
        }
        let delta = if own {
            0
        } else {
            list_delta(key, command, page)
        };
        let close = code == KeyCode::Esc || command == Some(Command::Act(Action::Quit));
        let chord = Chord::of(key);
        let toggled_off = |action| delta == 0 && self.keys.ends(Command::Act(action), chord);
        let (levels_off, files_off) = (toggled_off(Action::Levels), toggled_off(Action::Files));
        let tab = self.tabs.get(self.current);
        match &mut self.modal {
            Some(Modal::Help { top }) => {
                *top = top.saturating_add_signed(delta);
                if command == Some(Command::Act(Action::Keys)) {
                    return self.edit_keys();
                }
                if close
                    || command == Some(Command::Act(Action::Help))
                    || matches!(code, KeyCode::Enter | KeyCode::Char('?'))
                {
                    self.modal = None;
                }
            }
            Some(Modal::Levels { at }) => {
                let rows = tab.map(level_rows).unwrap_or_default();
                *at = step_in(*at, delta, rows.len());
                let at = *at;
                match code {
                    KeyCode::Char(' ') | KeyCode::Enter => {
                        if let Some(row) = rows.get(at) {
                            self.toggle_level(&row.name);
                        }
                    }
                    KeyCode::Char('a') => self.show_all_levels(),
                    _ if close || levels_off => self.modal = None,
                    _ => {}
                }
            }
            Some(Modal::Columns { at }) => {
                *at = step_in(*at, delta, Column::ALL.len());
                let at = *at;
                match code {
                    KeyCode::Char(' ') | KeyCode::Enter => self.toggle_column(at),
                    KeyCode::Char('a') => self.columns = Columns::default(),
                    _ if close => self.modal = None,
                    _ => {}
                }
            }
            Some(Modal::Files { at }) => {
                let files = tab.map(file_rows).unwrap_or_default();
                *at = step_in(*at, delta, files.len());
                let file = files.get(*at).map(|file| file.0);
                match code {
                    KeyCode::Char(' ') | KeyCode::Enter => {
                        if let Some(file) = file {
                            self.toggle_file(file);
                        }
                    }
                    KeyCode::Char('a') => self.show_all_files(),
                    _ if close || files_off => self.modal = None,
                    _ => {}
                }
            }
            Some(Modal::Pick { choices, at, .. }) => {
                *at = step_in(*at, delta, choices.len());
                match code {
                    KeyCode::Char(' ') => {
                        if let Some(choice) = choices.get_mut(*at) {
                            choice.on = !choice.on;
                        }
                        *at = step_in(*at, 1, choices.len());
                    }
                    KeyCode::Char('a') => {
                        let on = !choices.iter().all(|choice| choice.on);
                        choices.iter_mut().for_each(|choice| choice.on = on);
                    }
                    KeyCode::Enter => self.pick(),
                    _ if close => {
                        self.cancel_opening();
                        self.modal = None;
                    }
                    _ => {}
                }
            }
            Some(Modal::Detail { line, top }) => {
                *top = top.saturating_add_signed(delta);
                let wanted = match (code, command) {
                    (KeyCode::Char('y'), _) | (_, Some(Command::Act(Action::Copy))) => {
                        Some(line.message.clone())
                    }
                    (KeyCode::Char('r' | 'Y'), _) | (_, Some(Command::Act(Action::CopyLine))) => {
                        Some(line.raw.clone())
                    }
                    _ => None,
                };
                if let Some(wanted) = wanted {
                    self.modal = None;
                    self.copy_text(&wanted);
                } else if close || code == KeyCode::Enter {
                    self.modal = None;
                }
            }
            Some(Modal::Forget { name }) => {
                if code == KeyCode::Char('d') {
                    return;
                }
                let name = name.clone();
                self.modal = None;
                if matches!(code, KeyCode::Char('y' | 'Y')) {
                    self.forget(&name);
                }
            }
            _ => {}
        }
    }

    fn popup_menu(&mut self) {
        match self.modal {
            Some(Modal::Levels { at }) => {
                let rows = self.tab().map(level_rows).unwrap_or_default();
                if let Some(row) = rows.get(at) {
                    let (x, y) = self.corner(&Spot::Item(at));
                    self.level_menu(&row.name, x, y);
                }
            }
            Some(Modal::Files { at }) => {
                if let Some(file) = self.file_ids().get(at).copied() {
                    let (x, y) = self.corner(&Spot::Item(at));
                    self.file_menu(file, x, y);
                }
            }
            Some(Modal::Detail { .. }) => {
                self.modal = None;
                self.cursor_menu();
            }
            _ => {}
        }
    }

    pub fn corner(&self, spot: &Spot) -> (u16, u16) {
        self.hits
            .area(spot)
            .map_or((2, 4), |area| (area.x + 4, area.y + 1))
    }

    pub fn right_click(&mut self) {
        if self.screen == Screen::Home {
            return;
        }
        if let Some(stop) = self.button.clone() {
            return self.menu_at(stop.spot);
        }
        match self.focus {
            Focus::Logs => {
                self.cursor_menu();
                if self.modal.is_none() {
                    self.act(Action::Commands);
                }
            }
            Focus::Levels => {
                let rows = self.tab().map(level_rows).unwrap_or_default();
                if let Some(row) = rows.get(self.level_at) {
                    self.menu_at(Spot::Level(row.name.clone()));
                }
            }
            Focus::Files => {
                if let Some(file) = self.file_ids().get(self.file_at).copied() {
                    self.menu_at(Spot::File(file));
                }
            }
            Focus::Details if self.detail_at < self.detail_fields.len() => {
                self.menu_at(Spot::Field(self.detail_at));
            }
            Focus::Details => self.cursor_menu(),
        }
    }

    pub fn menu_at(&mut self, spot: Spot) {
        let (x, y) = self.corner(&spot);
        match spot {
            Spot::Level(name) | Spot::OnlyLevel(name) => self.level_menu(&name, x, y),
            Spot::File(file) | Spot::OnlyFile(file) => self.file_menu(file, x, y),
            Spot::Tab(at) | Spot::CloseTab(at) => self.tab_menu(at, x, y),
            Spot::Field(at) => self.field_menu(at, x, y),
            Spot::Timeline => self.cursor_time_menu(x, y),
            _ => self.act(Action::Commands),
        }
    }

    fn cursor_time_menu(&mut self, x: u16, y: u16) {
        if let Some(scale) = self.scale {
            let last = usize::from(scale.width).saturating_sub(1);
            let column = self.chart_at.min(last) as u16;
            self.time_menu(scale.at(scale.x + column), x, y);
        }
    }

    fn home_key(&mut self, key: KeyEvent) {
        let count = self.home.saved.len();
        let control = controlled(key);
        if key.code == KeyCode::Char('o') && control {
            return self.open_browser();
        }
        if let Some(stop) = self.button.clone()
            && self.button_key(stop, key)
        {
            return;
        }
        if self.home.typing {
            self.pending.clear();
            match key.code {
                KeyCode::BackTab => self.tab_step(false),
                KeyCode::Tab if self.home.input.text().is_empty() => self.tab_step(true),
                KeyCode::Enter => {
                    let typed = self.home.input.text().to_string();
                    if typed.trim().is_empty() {
                        self.open_browser();
                    } else {
                        self.open_text(&typed);
                    }
                }
                KeyCode::Esc if !self.home.input.text().is_empty() => {
                    self.home.input = Input::default();
                }
                KeyCode::Esc if count > 0 => self.home.typing = false,
                KeyCode::Esc => self.leave_home(),
                KeyCode::Down if count > 0 => self.home.typing = false,
                KeyCode::Tab => match open::complete(self.home.input.text()) {
                    Some(done) => self.home.input.set(done),
                    None => self.tab_step(true),
                },
                _ => {
                    let help =
                        |command| matches!(command, Command::Act(Action::Help | Action::Keys));
                    if !self.home.input.key(key)
                        && let Some(Command::Act(action)) = self.command_of(key, help)
                    {
                        self.act(action);
                    }
                }
            }
            return;
        }
        if self.pending.is_empty() && !control {
            match key.code {
                KeyCode::Enter => {
                    if let Some(saved) = self.home.saved.get(self.home.at).cloned() {
                        self.open_saved(&saved);
                    }
                    return;
                }
                KeyCode::Char('d') | KeyCode::Delete => return self.ask_forget(self.home.at),
                KeyCode::Char('o' | '/' | 'i' | 'a') => return self.home.typing = true,
                KeyCode::Char('b') => return self.open_browser(),
                KeyCode::Char('?') => return self.modal = Some(Modal::Help { top: 0 }),
                KeyCode::Esc => return self.leave_home(),
                _ => {}
            }
        } else if key.code == KeyCode::Esc {
            return self.pending.clear();
        }
        if let Step::Run(command) = self.take_keys(key, on_home) {
            self.home_command(command);
        }
    }

    pub fn home_command(&mut self, command: Command) {
        let count = self.home.saved.len();
        match command {
            Command::Down => self.home.at = step_in(self.home.at, 1, count),
            Command::Up if self.home.at == 0 => self.home.typing = true,
            Command::Up => self.home.at -= 1,
            Command::Colon => self.command_line(),
            Command::NextSection => self.tab_step(true),
            Command::PrevSection => self.tab_step(false),
            Command::Act(Action::Top) => self.home.at = 0,
            Command::Act(Action::Bottom) => self.home.at = count.saturating_sub(1),
            Command::Act(action) => self.act(action),
            _ => {}
        }
    }

    pub fn ask_forget(&mut self, at: usize) {
        if let Some(saved) = self.home.saved.get(at) {
            self.modal = Some(Modal::Forget {
                name: saved.name.clone(),
            });
        }
    }

    fn leave_home(&mut self) {
        if self.tabs.is_empty() {
            self.quit = true;
        } else {
            self.screen = Screen::Logs;
        }
    }

    pub fn walk(&mut self, delta: isize) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        if delta < 0 && tab.cursor == 0 {
            return self.load_earlier();
        }
        let target = tab.cursor.saturating_add_signed(delta);
        tab.move_to(&self.link, target);
    }

    fn logs_key(&mut self, key: KeyEvent) {
        if let Some(stop) = self.button.clone()
            && self.button_key(stop, key)
        {
            return;
        }
        if let Some(count) = self.yanking.take() {
            let copy = |command| command == Command::Act(Action::Copy);
            if self.command_of(key, copy).is_some() {
                self.yank(count, false);
            }
            return;
        }
        if self.pending.is_empty() {
            let plain = !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
            if let KeyCode::Char(digit @ '0'..='9') = key.code
                && plain
            {
                if self.focus == Focus::Levels && digit <= '5' {
                    self.count = None;
                    return self.toggle_digit(digit);
                }
                if digit != '0' || self.count.is_some() {
                    return self.push_count(digit);
                }
            }
            if key.code == KeyCode::Esc {
                return self.escape();
            }
            if plain && self.panel_action(key) {
                return self.count = None;
            }
        } else if key.code == KeyCode::Esc {
            self.count = None;
            return self.pending.clear();
        }
        match self.take_keys(key, |_| true) {
            Step::More => {}
            Step::Nothing => self.count = None,
            Step::Run(command) => self.perform(command),
        }
    }

    fn escape(&mut self) {
        let counted = self.count.take().is_some();
        if self.focus != Focus::Logs {
            self.focus = Focus::Logs;
        } else if !counted {
            self.back_out();
        }
    }

    pub fn perform(&mut self, command: Command) {
        let count = self.count.take();
        let anchored = self.tab().is_some_and(|tab| tab.anchor.is_some());
        if command == Command::Act(Action::Copy) && count.is_some() && !anchored {
            return self.yanking = count;
        }
        if self.focus != Focus::Logs && self.panel_command(command, count) {
            return;
        }
        let times = count.unwrap_or(1).max(1);
        let page = self.height.saturating_sub(1).max(1);
        let half = count.unwrap_or(page / 2 + 1);
        let pages = signed(page.saturating_mul(times));
        let across = SIDEWAYS.saturating_mul(times);
        match command {
            Command::Down => self.walk(signed(times)),
            Command::Up => self.walk(-signed(times)),
            Command::HalfDown => self.walk(signed(half)),
            Command::HalfUp => self.walk(-signed(half)),
            Command::PageDown => self.walk(pages),
            Command::PageUp => self.walk(-pages),
            Command::ScrollDown => self.scroll_view(signed(times)),
            Command::ScrollUp => self.scroll_view(-signed(times)),
            Command::Percent => {
                if let Some(percent) = count {
                    self.percent(percent);
                }
            }
            Command::ScreenTop => self.screen_line('H', times),
            Command::ScreenMiddle => self.screen_line('M', times),
            Command::ScreenBottom => self.screen_line('L', times),
            Command::LineTop => self.place_cursor_line('t'),
            Command::LineMiddle => self.place_cursor_line('z'),
            Command::LineBottom => self.place_cursor_line('b'),
            Command::Left => self.shift = self.shift.saturating_sub(across),
            Command::Right if !self.wrap => {
                self.shift = self.shift.saturating_add(across).min(MOST);
            }
            Command::Right => {}
            Command::LineStart => self.shift = 0,
            Command::LineEnd => self.line_end = true,
            Command::NextSection => self.tab_step(true),
            Command::PrevSection => self.tab_step(false),
            Command::PanelLeft => self.move_panel('h'),
            Command::PanelDown => self.move_panel('j'),
            Command::PanelUp => self.move_panel('k'),
            Command::PanelRight => self.move_panel('l'),
            Command::PanelNext => self.focus_next(true),
            Command::SearchNewer => self.start_search(true, true),
            Command::SearchOlder => self.start_search(false, true),
            Command::NextMatch => self.repeat_search(true, times),
            Command::PrevMatch => self.repeat_search(false, times),
            Command::Level(number) => self.toggle_digit(char::from(b'0' + number.min(9))),
            Command::Wider => self.widen(true),
            Command::Narrower => self.widen(false),
            Command::OpenLine => self.detail(),
            Command::GoTab => match count {
                Some(number) => self.go_tab(number.saturating_sub(1)),
                None => self.cycle_tabs(true, 1),
            },
            Command::Colon => self.command_line(),
            Command::Act(Action::Top) => self.goto(times),
            Command::Act(Action::Bottom) => match count {
                Some(line) => self.goto(line),
                None => self.act(Action::Bottom),
            },
            Command::Act(Action::Select) => {
                self.act(Action::Select);
                if times > 1 && !anchored {
                    self.walk(signed(times - 1));
                }
            }
            Command::Act(Action::CopyLine) => self.yank(times, true),
            Command::Act(Action::NextTab) => self.cycle_tabs(true, times),
            Command::Act(Action::PrevTab) => self.cycle_tabs(false, times),
            Command::Act(Action::Menu) => self.right_click(),
            Command::Act(action) => self.act(action),
        }
    }

    fn cycle_tabs(&mut self, forward: bool, times: usize) {
        for _ in 0..times % self.tabs.len().max(1) {
            self.switch_tab(forward);
        }
    }

    pub fn go_tab(&mut self, at: usize) {
        if at < self.tabs.len() {
            self.current = at;
            self.shift = 0;
        }
    }

    pub fn toggle_digit(&mut self, digit: char) {
        let rows = self.tab().map(level_rows).unwrap_or_default();
        let at = match digit {
            '0' => rows.len().checked_sub(1),
            digit => digit.to_digit(10).map(|number| number as usize - 1),
        };
        if let Some(row) = at.and_then(|at| rows.get(at)) {
            self.toggle_level(&row.name);
        }
    }

    pub fn goto(&mut self, line: usize) {
        if let Some(tab) = self.tabs.get_mut(self.current) {
            tab.move_to(&self.link, line.saturating_sub(1));
            tab.center = true;
        }
    }

    fn percent(&mut self, percent: usize) {
        let length = self.tab().map_or(0, |tab| tab.length);
        let line = length.saturating_mul(percent.min(100)) / 100;
        self.goto(line.max(1));
    }

    fn screen_line(&mut self, place: char, times: usize) {
        let Some((first, last)) = self.hits.rows() else {
            return;
        };
        let target = match place {
            'H' => first.saturating_add(times - 1).min(last),
            'L' => last.saturating_sub(times - 1).max(first),
            _ => first + (last - first) / 2,
        };
        if let Some(tab) = self.tabs.get_mut(self.current) {
            tab.move_to(&self.link, target);
        }
    }

    fn scroll_view(&mut self, delta: isize) {
        let visible = self.hits.rows().map_or(1, |(first, last)| last - first + 1);
        if let Some(tab) = self.tabs.get_mut(self.current) {
            tab.scroll_view(&self.link, delta, visible);
        }
    }

    fn place_cursor_line(&mut self, place: char) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        if tab.follow {
            tab.follow = false;
            tab.pin(&self.link);
        }
        match place {
            't' => tab.top = tab.cursor,
            'b' => tab.top = 0,
            _ => tab.center = true,
        }
    }

    pub fn yank(&mut self, count: usize, raw: bool) {
        if let Some(tab) = self.tabs.get_mut(self.current)
            && tab.anchor.is_none()
        {
            let last = tab.cursor.saturating_add(count.saturating_sub(1));
            tab.anchor = tab.line_at(last.min(tab.end().saturating_sub(1)));
        }
        if raw {
            self.act(Action::CopyLine);
        } else {
            self.act(Action::Copy);
        }
    }

    fn move_panel(&mut self, way: char) {
        let beside = self.details_beside;
        self.focus = match (self.focus, way) {
            (Focus::Logs, 'h') if self.side_shown => Focus::Levels,
            (Focus::Logs, 'l') if self.details_shown && beside => Focus::Details,
            (Focus::Logs, 'j') if self.details_shown && !beside => Focus::Details,
            (Focus::Levels, 'j') => Focus::Files,
            (Focus::Files, 'k') => Focus::Levels,
            (Focus::Levels | Focus::Files, 'l') => Focus::Logs,
            (Focus::Details, 'h') if beside => Focus::Logs,
            (Focus::Details, 'k') if !beside => Focus::Logs,
            (held, _) => held,
        };
    }

    fn panel_top(&mut self) {
        match self.focus {
            Focus::Logs => {}
            Focus::Levels => self.level_at = 0,
            Focus::Files => (self.file_at, self.reveal) = (0, true),
            Focus::Details => (self.detail_at, self.detail_top) = (0, 0),
        }
    }

    fn panel_action(&mut self, key: KeyEvent) -> bool {
        let listed = matches!(key.code, KeyCode::Char(' ' | 'a') | KeyCode::Enter);
        match self.focus {
            Focus::Logs => return false,
            Focus::Levels if listed => {
                let rows = self.tab().map(level_rows).unwrap_or_default();
                self.level_at = step_in(self.level_at, 0, rows.len());
                let Some(name) = rows.get(self.level_at).map(|row| row.name.clone()) else {
                    return false;
                };
                match key.code {
                    KeyCode::Char(' ') => self.toggle_level(&name),
                    KeyCode::Enter => self.only_level(&name),
                    _ => self.show_all_levels(),
                }
            }
            Focus::Files if listed => {
                let files = self.file_ids();
                self.file_at = step_in(self.file_at, 0, files.len());
                let Some(file) = files.get(self.file_at).copied() else {
                    return false;
                };
                match key.code {
                    KeyCode::Char(' ') => self.toggle_file(file),
                    KeyCode::Enter => self.only_file(file),
                    _ => self.show_all_files(),
                }
            }
            Focus::Details if key.code == KeyCode::Enter => {
                if let Some((name, value)) = self.detail_fields.get(self.detail_at).cloned() {
                    self.filter_field(&name, &value);
                }
            }
            _ => return false,
        }
        true
    }

    fn panel_command(&mut self, command: Command, count: Option<usize>) -> bool {
        let times = signed(count.unwrap_or(1).clamp(1, MOST));
        let delta = match command {
            Command::Down => times,
            Command::Up => -times,
            Command::HalfDown => 8,
            Command::HalfUp => -8,
            Command::PageDown => 8 * times,
            Command::PageUp => -8 * times,
            Command::Act(Action::Bottom) => FAR,
            Command::Act(Action::Top) => {
                self.panel_top();
                return true;
            }
            Command::Left | Command::Right => {
                self.focus = Focus::Logs;
                return true;
            }
            Command::Act(Action::Copy) if self.focus == Focus::Details => {
                let Some((_, value)) = self.detail_fields.get(self.detail_at).cloned() else {
                    return false;
                };
                self.copy_text(&value);
                return true;
            }
            _ => return false,
        };
        match self.focus {
            Focus::Logs => return false,
            Focus::Levels => {
                let rows = self.tab().map(level_rows).unwrap_or_default();
                self.level_at = step_in(self.level_at, delta, rows.len());
            }
            Focus::Files => {
                self.file_at = step_in(self.file_at, delta, self.file_ids().len());
                self.reveal = true;
            }
            Focus::Details => {
                let fields = self.detail_fields.len();
                let paging = !matches!(
                    command,
                    Command::Down | Command::Up | Command::Act(Action::Bottom)
                );
                let on_fields = !paging
                    && (delta > 0 && self.detail_at + 1 < fields
                        || delta < 0 && self.detail_at > 0);
                if delta == FAR {
                    self.detail_at = fields.saturating_sub(1);
                    self.detail_top = usize::MAX;
                } else if on_fields {
                    self.detail_at = step_in(self.detail_at, delta, fields);
                    self.reveal = true;
                } else {
                    self.detail_top = self.detail_top.saturating_add_signed(delta);
                }
            }
        }
        true
    }

    fn back_out(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        if tab.anchor.take().is_some() {
            return;
        }
        if tab.around.is_some() {
            return self.leave_surroundings();
        }
        self.clear_search();
    }

    pub fn paste(&mut self, pasted: &str) {
        if let Some((_, question)) = self.questions.front() {
            if !matches!(question, Question::TrustServer { .. }) {
                self.secret.insert(pasted);
            }
            return;
        }
        let takes_paste = self.screen == Screen::Home && self.busy().is_none();
        match &mut self.modal {
            Some(Modal::Prompt { input, .. }) => {
                input.insert(pasted);
                self.try_search();
            }
            Some(Modal::Palette { input, at }) => {
                input.insert(pasted);
                *at = 0;
            }
            Some(Modal::Browse(browser)) => {
                browser.input.insert(pasted);
                browser.at = 0;
            }
            Some(Modal::Time { input, .. }) => input.insert(pasted),
            Some(_) => {}
            None if takes_paste => {
                self.button = None;
                self.home.typing = true;
                self.home.input.insert(pasted);
            }
            None => {}
        }
    }
}
