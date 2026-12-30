use pulse_core::{Answer, Question, Row};
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::Position,
};

use crate::{
    app::action::{self, Action},
    app::browse::Kind,
    app::{App, Drag, Focus, Modal, Prompt, Screen, level_rows},
    input::hit::{Button, Spot},
    input::keys::step_in,
};

const WHEEL: isize = 3;
const SIDEWAYS: usize = 8;

impl App {
    pub fn mouse(&mut self, event: MouseEvent) -> bool {
        let (x, y) = (event.column, event.row);
        let spot = self.hits.at(x, y).cloned();
        if matches!(event.kind, MouseEventKind::Down(_)) {
            self.notice = None;
            (self.button, self.count) = (None, None);
            self.forget_keys();
        }
        match event.kind {
            MouseEventKind::Moved => return self.point(spot, x, y),
            MouseEventKind::ScrollDown => self.wheel(x, y, 1),
            MouseEventKind::ScrollUp => self.wheel(x, y, -1),
            MouseEventKind::ScrollLeft => self.shift = self.shift.saturating_sub(SIDEWAYS),
            MouseEventKind::ScrollRight if !self.wrap => self.shift += SIDEWAYS,
            MouseEventKind::Down(MouseButton::Left) => self.click(spot, x, y),
            MouseEventKind::Down(MouseButton::Right) => self.context(spot, x, y),
            MouseEventKind::Drag(MouseButton::Left) => {
                self.pointer = (x, y);
                self.drag_to(spot, y, x);
            }
            MouseEventKind::Up(MouseButton::Left) => self.release(x),
            _ => return false,
        }
        true
    }

    fn wheel(&mut self, x: u16, y: u16, delta: isize) {
        if !self.questions.is_empty() {
            return;
        }
        match &mut self.modal {
            Some(Modal::Help { top } | Modal::Detail { top, .. }) => {
                *top = top.saturating_add_signed(delta * WHEEL);
                return;
            }
            Some(Modal::Prompt {
                kind: Prompt::Search { .. },
                ..
            })
            | None => {}
            Some(Modal::Prompt { .. } | Modal::Forget { .. }) => return,
            Some(Modal::Keys(editor)) if editor.capture.is_some() => return,
            Some(_) => {
                let code = if delta > 0 {
                    KeyCode::Down
                } else {
                    KeyCode::Up
                };
                return self.key(KeyEvent::new(code, KeyModifiers::NONE));
            }
        }
        if self.screen == Screen::Home {
            if !self.home.saved.is_empty() {
                self.home.typing = false;
                self.home.at = step_in(self.home.at, delta, self.home.saved.len());
            }
            return;
        }
        match self.hits.panel(x, y) {
            Some(Spot::LevelPanel) => {
                let count = self.tab().map(level_rows).map_or(0, |rows| rows.len());
                self.level_at = step_in(self.level_at, delta, count);
            }
            Some(Spot::FilePanel) => {
                self.file_top = self.file_top.saturating_add_signed(delta * WHEEL);
            }
            Some(Spot::DetailPanel) => {
                self.detail_top = self.detail_top.saturating_add_signed(delta * WHEEL);
            }
            Some(Spot::Timeline) => {}
            _ => self.walk(delta * WHEEL),
        }
    }

    pub fn question_click(&mut self, spot: Option<Spot>) {
        match spot {
            Some(Spot::Button(Button::Accept)) => {
                if matches!(
                    self.questions.front(),
                    Some((_, Question::TrustServer { .. }))
                ) {
                    self.answer(Answer::Trust);
                } else {
                    self.submit_secret();
                }
            }
            Some(Spot::Button(Button::Cancel)) => self.answer(Answer::Cancel),
            _ => {}
        }
    }

    fn click(&mut self, spot: Option<Spot>, x: u16, y: u16) {
        if !self.questions.is_empty() {
            return self.question_click(spot);
        }
        let Some(spot) = spot else {
            return;
        };
        let double = self.double_click(&spot);
        if self.modal.is_some() {
            let inside = self
                .hits
                .area(&Spot::Popup)
                .is_some_and(|area| area.contains(Position::new(x, y)));
            match self.modal {
                Some(Modal::Prompt {
                    kind: Prompt::Search { .. },
                    ..
                }) => match spot {
                    Spot::SearchBox => return,
                    Spot::RegexSwitch => return self.flip_search(true),
                    Spot::CaseSwitch => return self.flip_search(false),
                    Spot::Act(action @ (Action::Older | Action::Newer)) => {
                        return self.act(action);
                    }
                    Spot::Act(Action::ClearSearch) => {
                        self.modal = None;
                        self.before_search = None;
                        return self.clear_search();
                    }
                    _ => self.keep_search(),
                },
                Some(Modal::Prompt { .. }) => self.modal = None,
                _ if inside => return self.popup_click(spot, double),
                _ => {
                    if matches!(self.modal, Some(Modal::Pick { .. })) {
                        self.cancel_opening();
                    }
                    self.modal = None;
                    return;
                }
            }
        }
        match self.screen {
            Screen::Home => self.home_click(spot, double),
            Screen::Logs => self.logs_click(spot, x, y, double),
        }
    }

    pub fn popup_click(&mut self, spot: Spot, double: bool) {
        if matches!(self.modal, Some(Modal::Keys(_))) {
            return self.editor_click(spot, double);
        }
        if matches!(spot, Spot::Button(Button::Cancel | Button::Close)) {
            if matches!(self.modal, Some(Modal::Pick { .. })) {
                self.cancel_opening();
            }
            self.modal = None;
            return;
        }
        let tab = self.tabs.get(self.current);
        match (&mut self.modal, spot) {
            (Some(Modal::Menu { items, .. }), Spot::Item(at)) => {
                if let Some(picked) = items.get(at).map(|held| held.item.clone()) {
                    self.run_item(picked);
                }
            }
            (Some(Modal::Palette { input, .. }), Spot::Item(at)) => {
                let picked = action::matching(input.text()).get(at).copied();
                self.modal = None;
                if let Some(picked) = picked {
                    self.act(picked);
                }
            }
            (Some(Modal::Time { .. }), Spot::Item(at)) => self.preset(at),
            (Some(Modal::Levels { at }), Spot::Item(row)) => {
                *at = row;
                let name = tab
                    .map(level_rows)
                    .and_then(|rows| rows.get(row).map(|row| row.name.clone()));
                if let Some(name) = name {
                    self.toggle_level(&name);
                }
            }
            (Some(Modal::Columns { at }), Spot::Item(row)) => {
                *at = row;
                self.toggle_column(row);
            }
            (Some(Modal::Files { at }), Spot::Item(row)) => {
                *at = row;
                if let Some(file) = self.file_ids().get(row).copied() {
                    self.toggle_file(file);
                }
            }
            (Some(Modal::Pick { choices, at, .. }), Spot::Item(row)) => {
                *at = row;
                if double {
                    let ticked = choices.iter().filter(|choice| choice.on).count();
                    if let Some(choice) = choices.get_mut(row) {
                        choice.on = ticked > 0 || choice.on;
                    }
                    self.pick();
                } else if let Some(choice) = choices.get_mut(row) {
                    choice.on = !choice.on;
                }
            }
            (Some(Modal::Pick { .. }), Spot::Button(Button::Accept)) => self.pick(),
            (Some(Modal::Pick { choices, .. }), Spot::Button(Button::All)) => {
                let on = !choices.iter().all(|choice| choice.on);
                choices.iter_mut().for_each(|choice| choice.on = on);
            }
            (Some(Modal::Browse(browser)), Spot::Item(row)) => {
                browser.at = row;
                match browser.current() {
                    Some(entry) if matches!(entry.kind, Kind::Log { .. }) => {
                        if double {
                            browser.ticked.insert(entry.name);
                            self.browse_open();
                        } else {
                            browser.tick(row);
                        }
                    }
                    Some(entry) => {
                        let folder = match entry.kind {
                            Kind::Up => browser.parent(),
                            _ => Some(browser.folder.join(&entry.name)),
                        };
                        if let Some(folder) = folder {
                            browser.go(folder, self.files.as_ref());
                        }
                    }
                    None => {}
                }
            }
            (Some(Modal::Browse(_)), Spot::Button(Button::Accept)) => self.browse_open(),
            (Some(Modal::Browse(_)), Spot::Button(Button::Folder)) => self.browse_folder(),
            (Some(Modal::Browse(_)), Spot::Button(Button::Up)) => self.browse_up(),
            (Some(Modal::Browse(browser)), Spot::Button(Button::All)) => browser.tick_all(),
            (Some(Modal::Help { .. }), Spot::Act(action)) => {
                self.modal = None;
                self.act(action);
            }
            (Some(Modal::Detail { .. }), Spot::Field(at)) => {
                if let Some((name, value)) = self.detail_fields.get(at).cloned() {
                    self.modal = None;
                    self.filter_field(&name, &value);
                }
            }
            (Some(Modal::Detail { line, .. }), Spot::Act(action @ Action::Copy))
            | (Some(Modal::Detail { line, .. }), Spot::Act(action @ Action::CopyLine)) => {
                let wanted = if action == Action::Copy {
                    line.message.clone()
                } else {
                    line.raw.clone()
                };
                self.modal = None;
                self.copy_text(&wanted);
            }
            (Some(Modal::Detail { .. }), Spot::Act(action)) => {
                self.modal = None;
                self.act(action);
            }
            (Some(Modal::Detail { .. }), Spot::OnlyLevel(name)) => {
                self.modal = None;
                self.only_level(&name);
            }
            (Some(Modal::Detail { .. }), Spot::OnlyFile(file)) => {
                self.modal = None;
                self.only_file(file);
            }
            (Some(Modal::Forget { name }), Spot::Button(Button::Accept)) => {
                let name = name.clone();
                self.modal = None;
                self.forget(&name);
            }
            _ => {}
        }
    }

    pub fn home_click(&mut self, spot: Spot, double: bool) {
        match spot {
            Spot::HomeInput => self.home.typing = true,
            Spot::Saved(at) => {
                self.home.at = at;
                self.home.typing = false;
                if double && let Some(saved) = self.home.saved.get(at).cloned() {
                    self.open_saved(&saved);
                }
            }
            Spot::DeleteSaved(at) => {
                self.home.at = at;
                self.ask_forget(at);
            }
            Spot::Button(Button::Accept) => {
                let typed = self.home.input.text().to_string();
                if !typed.trim().is_empty() {
                    self.open_text(&typed);
                } else if let Some(saved) = self.home.saved.get(self.home.at).cloned()
                    && !self.home.typing
                {
                    self.open_saved(&saved);
                } else {
                    self.open_browser();
                }
            }
            Spot::Button(Button::Folder) => self.open_browser(),
            Spot::Act(action) => self.act(action),
            Spot::Tab(at) => {
                self.current = at;
                self.screen = Screen::Logs;
            }
            Spot::CloseTab(at) => {
                self.current = at;
                self.close_tab();
            }
            _ => {}
        }
    }

    pub fn logs_click(&mut self, spot: Spot, x: u16, y: u16, double: bool) {
        match spot {
            Spot::Tab(at) => {
                self.current = at;
                self.shift = 0;
            }
            Spot::CloseTab(at) => {
                self.current = at;
                self.close_tab();
            }
            Spot::Act(action) => self.act(action),
            Spot::SearchBox => self.start_search(false, false),
            Spot::RegexSwitch => self.flip_search(true),
            Spot::CaseSwitch => self.flip_search(false),
            Spot::Timeline => self.drag = Some(Drag::Time { from: x, to: x }),
            Spot::Row(row) => {
                self.focus = Focus::Logs;
                let Some(tab) = self.tabs.get_mut(self.current) else {
                    return;
                };
                tab.anchor = None;
                tab.move_to(&self.link, row);
                self.pressed = tab.cursor_line;
                self.drag = Some(Drag::Rows);
                if double {
                    self.drag = None;
                    self.detail();
                }
            }
            Spot::LogPanel => self.focus = Focus::Logs,
            Spot::Scrollbar => {
                self.focus = Focus::Logs;
                self.drag = Some(Drag::Bar);
                self.scroll_bar(y);
            }
            Spot::Level(name) => {
                self.focus = Focus::Levels;
                let rows = self.tab().map(level_rows).unwrap_or_default();
                self.level_at = rows.iter().position(|row| row.name == name).unwrap_or(0);
                self.toggle_level(&name);
            }
            Spot::OnlyLevel(name) => self.only_level(&name),
            Spot::File(file) => {
                self.focus = Focus::Files;
                let files = self.file_ids();
                self.file_at = files.iter().position(|held| *held == file).unwrap_or(0);
                self.toggle_file(file);
            }
            Spot::OnlyFile(file) => self.only_file(file),
            Spot::LevelPanel => self.focus = Focus::Levels,
            Spot::FilePanel => self.focus = Focus::Files,
            Spot::DetailPanel => self.focus = Focus::Details,
            Spot::Field(at) => {
                self.focus = Focus::Details;
                self.detail_at = at;
                if let Some((name, value)) = self.detail_fields.get(at).cloned() {
                    self.filter_field(&name, &value);
                }
            }
            _ => {}
        }
    }

    fn context(&mut self, spot: Option<Spot>, x: u16, y: u16) {
        if !self.questions.is_empty() {
            return;
        }
        match self.modal {
            Some(Modal::Prompt {
                kind: Prompt::Search { .. },
                ..
            }) => self.keep_search(),
            Some(Modal::Pick { .. } | Modal::Forget { .. } | Modal::Keys(_)) => return,
            _ => self.modal = None,
        }
        if self.screen == Screen::Home {
            return;
        }
        match spot {
            Some(Spot::Row(row)) => {
                self.focus = Focus::Logs;
                let Some(tab) = self.tabs.get_mut(self.current) else {
                    return;
                };
                let chosen = tab.anchor.and_then(|_| tab.selected());
                let inside = tab.line_at(row).is_some_and(|line| {
                    chosen.is_some_and(|(from, to)| (from..=to).contains(&line))
                });
                if !inside {
                    tab.anchor = None;
                    tab.move_to(&self.link, row);
                }
                self.line_menu(row, x, y);
            }
            Some(Spot::Level(name) | Spot::OnlyLevel(name)) => self.level_menu(&name, x, y),
            Some(Spot::File(file) | Spot::OnlyFile(file)) => self.file_menu(file, x, y),
            Some(Spot::Tab(at) | Spot::CloseTab(at)) => self.tab_menu(at, x, y),
            Some(Spot::Timeline) => {
                if let Some(scale) = self.scale {
                    self.time_menu(scale.at(x), x, y);
                }
            }
            Some(Spot::Field(at)) => {
                self.detail_at = at;
                self.field_menu(at, x, y);
            }
            _ => self.act(Action::Commands),
        }
    }

    fn drag_to(&mut self, spot: Option<Spot>, y: u16, x: u16) {
        match self.drag {
            Some(Drag::Rows) => {
                let Some(area) = self.hits.area(&Spot::LogPanel) else {
                    return;
                };
                let pressed = self.pressed;
                let edge = if y <= area.y {
                    -1
                } else if y >= area.bottom().saturating_sub(1) {
                    1
                } else {
                    0
                };
                let Some(tab) = self.tabs.get_mut(self.current) else {
                    return;
                };
                if pressed.is_none() {
                    return;
                }
                if edge != 0 {
                    tab.anchor = tab.anchor.or(pressed);
                    return self.walk(edge);
                }
                if let Some(Spot::Row(row)) = spot
                    && matches!(tab.row(row), Some(Row::Line { .. }))
                    && (row != tab.cursor || tab.anchor.is_some())
                {
                    tab.anchor = tab.anchor.or(pressed);
                    tab.move_to(&self.link, row);
                }
            }
            Some(Drag::Bar) => self.scroll_bar(y),
            Some(Drag::Time { from, .. }) => self.drag = Some(Drag::Time { from, to: x }),
            None => {}
        }
    }

    fn release(&mut self, x: u16) {
        if let Some(Drag::Time { from, .. }) = self.drag.take()
            && let Some(scale) = self.scale
        {
            if from == x {
                self.jump_to_time(scale.at(from));
            } else {
                self.select_times(scale.at(from.min(x)), scale.until(from.max(x)));
            }
        }
        self.pressed = None;
    }
}
