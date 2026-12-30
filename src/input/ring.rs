use pulse_core::Question;
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Position, Rect},
};

use crate::{
    app::action::Action,
    app::open,
    app::{App, Focus, Modal, Screen},
    input::hit::{Button, Hits, Spot},
    input::keymap::{Command, Step},
    input::keys::on_home,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Logs,
    Levels,
    Files,
    Details,
    Status,
    Header,
    Tools,
    Chart,
    Input,
    Open,
    Saved,
    Popup,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub zone: Zone,
    pub spot: Spot,
}

impl Stop {
    pub fn is_panel(&self) -> bool {
        matches!(
            self.spot,
            Spot::LogPanel
                | Spot::FilePanel
                | Spot::LevelPanel
                | Spot::DetailPanel
                | Spot::HomeInput
                | Spot::Saved(_)
        )
    }
}

fn belongs(zone: Zone, spot: &Spot, saved: usize) -> bool {
    match zone {
        Zone::Logs => matches!(spot, Spot::LogPanel),
        Zone::Levels => matches!(spot, Spot::LevelPanel),
        Zone::Files => matches!(spot, Spot::FilePanel),
        Zone::Details => matches!(spot, Spot::DetailPanel | Spot::Act(_)),
        Zone::Status => matches!(spot, Spot::Act(_) | Spot::Level(_)),
        Zone::Header => matches!(spot, Spot::Tab(_) | Spot::CloseTab(_) | Spot::Act(_)),
        Zone::Tools => matches!(
            spot,
            Spot::SearchBox | Spot::Act(_) | Spot::RegexSwitch | Spot::CaseSwitch
        ),
        Zone::Chart => matches!(spot, Spot::Timeline),
        Zone::Input => matches!(spot, Spot::HomeInput),
        Zone::Open => matches!(spot, Spot::Button(Button::Accept | Button::Folder)),
        Zone::Saved => matches!(spot, Spot::Saved(at) | Spot::DeleteSaved(at) if *at == saved),
        Zone::Popup => matches!(
            spot,
            Spot::Button(_)
                | Spot::Act(_)
                | Spot::OnlyLevel(_)
                | Spot::OnlyFile(_)
                | Spot::Field(_)
        ),
    }
}

fn within<'a>(
    spots: impl Iterator<Item = &'a (Rect, Spot)>,
    zone: Zone,
    area: Rect,
    saved: usize,
) -> Vec<Stop> {
    let mut found: Vec<(bool, u16, u16, &Spot)> = spots
        .filter(|(at, spot)| area.contains(Position::new(at.x, at.y)) && belongs(zone, spot, saved))
        .map(|(at, spot)| {
            let panel = Stop {
                zone,
                spot: spot.clone(),
            }
            .is_panel();
            (!panel, at.y, at.x, spot)
        })
        .collect();
    found.sort_by_key(|(button, y, x, _)| (*button, *y, *x));
    let mut stops: Vec<Stop> = Vec::new();
    for (.., spot) in found {
        if !stops.iter().any(|stop| &stop.spot == spot) {
            stops.push(Stop {
                zone,
                spot: spot.clone(),
            });
        }
    }
    stops
}

pub fn stops(hits: &Hits, areas: &[(Zone, Rect)], saved: usize) -> Vec<Stop> {
    areas
        .iter()
        .flat_map(|&(zone, area)| within(hits.iter(), zone, area, saved))
        .collect()
}

pub fn popup_stops(hits: &Hits) -> Vec<Stop> {
    let Some(area) = hits.area(&Spot::Popup) else {
        return Vec::new();
    };
    let below_title = Rect::new(
        area.x,
        area.y + 1,
        area.width,
        area.height.saturating_sub(1),
    );
    within(hits.above(&Spot::Popup), Zone::Popup, below_title, 0)
}

fn neighbour(at: Option<usize>, count: usize, forward: bool) -> usize {
    match at {
        Some(at) if forward => (at + 1) % count,
        Some(at) => (at + count - 1) % count,
        None if forward => 0,
        None => count - 1,
    }
}

impl App {
    pub fn panel_focused(&self, panel: Focus) -> bool {
        self.focus == panel && self.button.is_none()
    }

    pub fn held(&self, zone: Zone) -> Option<Spot> {
        if self.modal.is_some() || !self.questions.is_empty() {
            return None;
        }
        self.button
            .as_ref()
            .filter(|stop| stop.zone == zone)
            .map(|stop| stop.spot.clone())
    }

    fn at_stop(&self) -> Option<usize> {
        if let Some(button) = &self.button {
            return self.ring.iter().position(|stop| stop == button);
        }
        let zone = match self.screen {
            Screen::Home if self.home.typing => Zone::Input,
            Screen::Home => Zone::Saved,
            Screen::Logs => match self.focus {
                Focus::Logs => Zone::Logs,
                Focus::Levels => Zone::Levels,
                Focus::Files => Zone::Files,
                Focus::Details => Zone::Details,
            },
        };
        self.ring
            .iter()
            .position(|stop| stop.zone == zone && stop.is_panel())
    }

    pub fn tab_step(&mut self, forward: bool) {
        self.count = None;
        self.forget_keys();
        if self.ring.is_empty() {
            return;
        }
        let next = neighbour(self.at_stop(), self.ring.len(), forward);
        self.land(self.ring[next].clone());
    }

    fn row_step(&mut self, forward: bool) {
        let Some(at) = self.at_stop() else {
            return;
        };
        let next = if forward {
            at.checked_add(1)
        } else {
            at.checked_sub(1)
        };
        if let Some(stop) = next.and_then(|next| self.ring.get(next))
            && !stop.is_panel()
            && stop.zone == self.ring[at].zone
        {
            self.land(stop.clone());
        }
    }

    fn land(&mut self, stop: Stop) {
        if !stop.is_panel() {
            if stop.zone == Zone::Chart {
                self.chart_start();
            }
            self.focus = match stop.zone {
                Zone::Details => Focus::Details,
                _ => Focus::Logs,
            };
            self.button = Some(stop);
            return;
        }
        self.button = None;
        match stop.zone {
            Zone::Logs => self.focus = Focus::Logs,
            Zone::Levels => self.focus = Focus::Levels,
            Zone::Files => self.focus = Focus::Files,
            Zone::Details => self.focus = Focus::Details,
            Zone::Input => self.home.typing = true,
            Zone::Saved => self.home.typing = false,
            _ => {}
        }
    }

    fn press(&mut self, stop: Stop) {
        if stop.zone == Zone::Chart {
            return self.chart_apply();
        }
        let focus = self.focus;
        match (self.screen, stop.spot) {
            (Screen::Home, spot) => self.home_click(spot, false),
            (Screen::Logs, Spot::SearchBox) => {
                self.button = None;
                self.start_search(false, false);
            }
            (Screen::Logs, Spot::Level(name)) => self.toggle_level(&name),
            (Screen::Logs, Spot::CloseTab(at)) => {
                self.current = at;
                self.close_tab();
                self.button = Some(Stop {
                    zone: Zone::Header,
                    spot: Spot::Tab(self.current),
                });
            }
            (Screen::Logs, spot) => self.logs_click(spot, 0, 0, false),
        }
        if self.focus != focus {
            self.button = None;
        }
    }

    pub fn button_key(&mut self, stop: Stop, key: KeyEvent) -> bool {
        let sequence = !self.pending.is_empty();
        if !sequence {
            if stop.zone == Zone::Chart && self.chart_key(key) {
                return true;
            }
            let plain = !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
            match key.code {
                KeyCode::Enter | KeyCode::Char(' ') if plain => {
                    self.press(stop);
                    return true;
                }
                KeyCode::Esc => {
                    self.button = None;
                    return true;
                }
                _ => {}
            }
        } else if key.code == KeyCode::Esc {
            self.forget_keys();
            self.button = None;
            return true;
        }
        let home = self.screen == Screen::Home;
        let wanted = |command| {
            !home
                || on_home(command)
                || matches!(
                    command,
                    Command::Left | Command::Right | Command::Act(Action::Menu)
                )
        };
        match self.take_keys(key, wanted) {
            Step::More => {}
            Step::Run(Command::NextSection) => self.tab_step(true),
            Step::Run(Command::PrevSection) => self.tab_step(false),
            Step::Run(Command::Left) => self.row_step(false),
            Step::Run(Command::Right) => self.row_step(true),
            Step::Run(Command::Act(Action::Menu)) => self.right_click(),
            Step::Run(command) => {
                self.button = None;
                if home {
                    self.home_command(command);
                } else {
                    self.perform(command);
                }
            }
            Step::Nothing => {
                self.button = None;
                return sequence;
            }
        }
        true
    }

    fn chart_start(&mut self) {
        self.chart_from = None;
        let Some(scale) = self.scale else {
            return;
        };
        let line = self.tab().and_then(|tab| tab.cursor_line);
        self.chart_at = line.map_or(usize::MAX, |line| scale.column_of(line.at));
    }

    fn chart_key(&mut self, key: KeyEvent) -> bool {
        let Some(scale) = self.scale else {
            return false;
        };
        if let KeyCode::Char(digit @ '0'..='9') = key.code
            && (digit != '0' || self.count.is_some())
        {
            self.push_count(digit);
            return true;
        }
        let last = usize::from(scale.width).saturating_sub(1);
        let at = self.chart_at.min(last);
        let count = self.count.unwrap_or(1);
        let leap = count.saturating_mul(10);
        let command = self.command_of(key, |command| {
            matches!(
                command,
                Command::Left
                    | Command::Right
                    | Command::LineStart
                    | Command::LineEnd
                    | Command::Act(Action::Select)
            )
        });
        self.chart_at = match (key.code, command) {
            (KeyCode::Home, _) | (_, Some(Command::LineStart)) => 0,
            (KeyCode::End, _) | (_, Some(Command::LineEnd)) => last,
            (_, Some(Command::Left)) => at.saturating_sub(count),
            (_, Some(Command::Right)) => at.saturating_add(count).min(last),
            (KeyCode::Char('b'), _) => at.saturating_sub(leap),
            (KeyCode::Char('w'), _) => at.saturating_add(leap).min(last),
            (_, Some(Command::Act(Action::Select))) => {
                self.chart_from = self.chart_from.map_or(Some(at), |_| None);
                at
            }
            (KeyCode::Esc, _) if self.chart_from.is_some() => {
                self.chart_from = None;
                at
            }
            _ => return false,
        };
        self.count = None;
        true
    }

    fn chart_apply(&mut self) {
        let Some(scale) = self.scale else {
            return;
        };
        let last = usize::from(scale.width).saturating_sub(1);
        let to = self.chart_at.min(last);
        let x = |column: usize| scale.x + column as u16;
        match self.chart_from.take() {
            Some(from) if from != to => {
                self.select_times(scale.at(x(from.min(to))), scale.until(x(from.max(to))));
            }
            _ => self.jump_to_time(scale.at(x(to))),
        }
        self.button = None;
        self.focus = Focus::Logs;
    }

    pub fn popup_tab(&mut self, forward: bool) {
        let cycled = |at: &mut usize, count: usize| {
            *at = neighbour(Some(*at), count.max(1), forward);
        };
        if self.questions.is_empty() {
            match &mut self.modal {
                Some(Modal::Menu { at, items, .. }) => return cycled(at, items.len()),
                Some(Modal::Palette { input, at }) => {
                    let count = crate::app::action::matching(input.text()).len();
                    return cycled(at, count);
                }
                Some(Modal::Time { at, .. }) => return cycled(at, crate::app::act::PRESETS.len()),
                Some(Modal::Browse(browser)) if forward && browser.is_path() => {
                    if let Some(done) = open::complete(browser.input.text()) {
                        browser.input.set(done);
                        browser.at = 0;
                        return;
                    }
                }
                _ => {}
            }
        }
        let count = self.ring.len() + 1;
        let next = neighbour(Some(self.chosen()), count, forward);
        self.choice = next.checked_sub(1).map(|at| self.ring[at].spot.clone());
    }

    fn chosen(&self) -> usize {
        self.choice
            .as_ref()
            .and_then(|choice| self.ring.iter().position(|stop| &stop.spot == choice))
            .map_or(0, |at| at + 1)
    }

    fn popup_takes_text(&self) -> bool {
        match self.questions.front() {
            Some((_, question)) => !matches!(question, Question::TrustServer { .. }),
            None => matches!(self.modal, Some(Modal::Browse(_))),
        }
    }

    pub fn choice_key(&mut self, key: KeyEvent) -> bool {
        let Some(choice) = self.choice.clone() else {
            return false;
        };
        if matches!(key.code, KeyCode::Char(_)) && self.popup_takes_text() {
            self.choice = None;
            return false;
        }
        let at = self.chosen();
        let command = self.command_of(key, |command| {
            matches!(
                command,
                Command::Left | Command::Right | Command::Act(Action::Menu)
            )
        });
        match (key.code, command) {
            (KeyCode::Enter | KeyCode::Char(' '), _) if !self.questions.is_empty() => {
                self.question_click(Some(choice));
            }
            (KeyCode::Enter | KeyCode::Char(' '), _) => self.popup_click(choice, false),
            (_, Some(Command::Left)) if at > 1 => {
                self.choice = Some(self.ring[at - 2].spot.clone());
            }
            (_, Some(Command::Right)) if at > 0 && at < self.ring.len() => {
                self.choice = Some(self.ring[at].spot.clone());
            }
            (_, Some(Command::Left | Command::Right)) => {}
            (_, Some(Command::Act(Action::Menu)))
                if matches!(
                    choice,
                    Spot::OnlyLevel(_) | Spot::OnlyFile(_) | Spot::Field(_)
                ) && self.questions.is_empty() =>
            {
                self.choice = None;
                self.menu_at(choice);
            }
            _ => {
                self.choice = None;
                return false;
            }
        }
        true
    }
}
