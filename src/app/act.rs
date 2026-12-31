use std::{
    collections::HashSet,
    env,
    path::PathBuf,
    time::{Duration, Instant},
};

use pulse_core::{DAY, FileId, LevelSet, Millis, OTHER_LEVEL, Row, Selection, toggle_term};

use crate::{
    app::action::Action,
    app::browse::{Browser, Kind},
    app::clipboard,
    app::open::{Origin, Want},
    app::tab::Search,
    app::{
        App, Focus, Item, MenuItem, Modal, Prompt, Request, Screen, end_around, file_rows,
        level_rows,
    },
    input::Input,
    input::hit::Spot,
    input::keymap,
    paths,
    ui::rows::{Column, Columns, fit_short},
    ui::text,
};

pub const PRESETS: [(&str, &str); 7] = [
    ("Last 15 minutes", "15m"),
    ("Last hour", "1h"),
    ("Last 6 hours", "6h"),
    ("Last 24 hours", "24h"),
    ("The newest day", "newest"),
    ("The day before", "before"),
    ("All times", "all"),
];

const DOUBLE: Duration = Duration::from_millis(400);

fn item(label: impl Into<String>, key: &str, item: Item) -> MenuItem {
    let chord = keymap::parse(key).filter(|keys| keys.len() == 1);
    MenuItem {
        label: label.into(),
        key: key.into(),
        chord: chord.map(|keys| keys[0]),
        item,
    }
}

impl App {
    fn bound(&self, label: impl Into<String>, action: Action, item: Item) -> MenuItem {
        let command = keymap::command_for(action);
        MenuItem {
            label: label.into(),
            key: self.keys.show(command),
            chord: self.keys.single(command),
            item,
        }
    }

    fn run(&self, action: Action) -> MenuItem {
        self.bound(action.name(), action, Item::Run(action))
    }

    pub fn act(&mut self, action: Action) {
        if self.screen == Screen::Home {
            match action {
                Action::Open => self.open_browser(),
                Action::Help => self.modal = Some(Modal::Help { top: 0 }),
                Action::Keys => self.edit_keys(),
                Action::Utc => self.toggle_utc(),
                Action::Quit => self.quit = true,
                _ => {}
            }
            return;
        }
        match action {
            Action::Search => self.start_search(false, false),
            Action::Older => self.step_match(false),
            Action::Newer => self.step_match(true),
            Action::OnlyMatches => self.only_matches(),
            Action::ClearSearch => self.clear_search(),
            Action::Time => {
                self.modal = Some(Modal::Time {
                    at: 0,
                    input: Input::default(),
                })
            }
            Action::ClearTime => self.time_range("all"),
            Action::Follow => self.toggle_follow(),
            Action::Top => {
                if let Some(tab) = self.tabs.get_mut(self.current) {
                    tab.move_to(&self.link, 0);
                }
            }
            Action::Bottom => {
                if let Some(tab) = self.tabs.get_mut(self.current) {
                    tab.follow_on(&self.link);
                }
            }
            Action::Menu => self.cursor_menu(),
            Action::Around => self.surroundings(),
            Action::Select => {
                if let Some(tab) = self.tabs.get_mut(self.current) {
                    tab.anchor = match tab.anchor {
                        Some(_) => None,
                        None => tab.cursor_line,
                    };
                }
            }
            Action::Copy => self.copy(),
            Action::CopyLine => self.copy_lines(),
            Action::Details => {
                self.details = !self.details;
                if self.details && !self.details_fit {
                    self.say("The window is too small for the side details. Enter opens them.");
                }
            }
            Action::Sidebar => {
                self.sidebar = !self.sidebar;
                if self.sidebar && !self.side_fits {
                    let levels = self.keys.hint(Action::Levels);
                    let files = self.keys.hint(Action::Files);
                    let still = if levels.is_empty() || files.is_empty() {
                        String::new()
                    } else {
                        format!(" {levels} and {files} still work.")
                    };
                    self.say(format!(
                        "The window is too narrow for the side panel.{still}"
                    ));
                }
            }
            Action::Wrap => {
                self.wrap = !self.wrap;
                self.shift = 0;
            }
            Action::Fields => self.columns.toggle(Column::Fields),
            Action::Columns => self.modal = Some(Modal::Columns { at: 0 }),
            Action::AllColumns => self.columns = Columns::default(),
            Action::Utc => self.toggle_utc(),
            Action::Levels if self.side_shown => self.focus = Focus::Levels,
            Action::Levels => self.modal = Some(Modal::Levels { at: 0 }),
            Action::AllLevels => self.show_all_levels(),
            Action::Files if self.side_shown => self.focus = Focus::Files,
            Action::Files => self.modal = Some(Modal::Files { at: 0 }),
            Action::AllFiles => self.show_all_files(),
            Action::LoadOlder => self.load_earlier(),
            Action::LoadAll => self.load_everything(),
            Action::Open => self.open_browser(),
            Action::Projects => self.show_home(),
            Action::Save => self.prompt(Prompt::SaveAs),
            Action::NextTab => self.switch_tab(true),
            Action::PrevTab => self.switch_tab(false),
            Action::CloseTab => self.close_tab(),
            Action::Reconnect => self.reconnect(true),
            Action::Disconnect => self.reconnect(false),
            Action::Commands => {
                self.modal = Some(Modal::Palette {
                    input: Input::default(),
                    at: 0,
                });
            }
            Action::Help => self.modal = Some(Modal::Help { top: 0 }),
            Action::Keys => self.edit_keys(),
            Action::Quit => self.quit = true,
        }
    }

    fn toggle_follow(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.current) {
            if tab.follow {
                tab.follow = false;
                tab.pin(&self.link);
            } else {
                tab.follow_on(&self.link);
            }
        }
    }

    pub fn clear_search(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.current)
            && !tab.search.text.is_empty()
        {
            tab.search.text.clear();
            tab.search.only_matches = false;
            tab.refilter(&self.link);
            self.notice = None;
        }
    }

    pub fn flip_search(&mut self, regex: bool) {
        if let Some(Modal::Prompt {
            kind:
                Prompt::Search {
                    regex: held_regex,
                    match_case,
                    ..
                },
            ..
        }) = &mut self.modal
        {
            if regex {
                *held_regex = !*held_regex;
            } else {
                *match_case = !*match_case;
            }
            return self.try_search();
        }
        let Some(tab) = self.tab() else {
            return;
        };
        let mut search: Search = tab.search.clone();
        if regex {
            search.regex = !search.regex;
        } else {
            search.match_case = !search.match_case;
        }
        if search.text.is_empty() {
            if let Some(tab) = self.tabs.get_mut(self.current) {
                tab.search = search;
            }
            return;
        }
        self.apply_search(search);
    }

    pub fn only_level(&mut self, name: &str) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let others: HashSet<String> = level_rows(tab)
            .into_iter()
            .map(|row| row.name)
            .filter(|held| held != name)
            .collect();
        end_around(tab);
        if tab.hidden_levels == others {
            tab.hidden_levels.clear();
        } else {
            tab.hidden_levels = others;
        }
        tab.refilter(&self.link);
    }

    pub fn only_file(&mut self, file: FileId) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let others: HashSet<FileId> = file_rows(tab)
            .into_iter()
            .map(|row| row.0)
            .filter(|held| *held != file)
            .collect();
        end_around(tab);
        if tab.hidden_files == others {
            tab.hidden_files.clear();
        } else {
            tab.hidden_files = others;
        }
        tab.refilter(&self.link);
    }

    pub fn filter_field(&mut self, name: &str, value: &str) {
        let Some(tab) = self.tab() else {
            return;
        };
        let kept = if tab.search.regex {
            ""
        } else {
            tab.search.text.as_str()
        };
        let text = toggle_term(kept, name, value);
        let search = Search {
            only_matches: !text.is_empty(),
            text,
            regex: false,
            match_case: tab.search.match_case,
            newer: tab.search.newer,
        };
        self.search(search);
    }

    pub fn jump_to_time(&mut self, at: Millis) {
        if let Some(tab) = self.tabs.get_mut(self.current) {
            tab.go_to_time(&self.link, at);
        }
    }

    pub fn select_times(&mut self, one: Millis, other: Millis) {
        let Some((start, end)) = self.tab().and_then(|tab| tab.overview.span) else {
            return;
        };
        let range = Selection::from_drag(one, other, start, end);
        self.set_range(range);
    }

    fn set_range(&mut self, range: Selection) {
        let clock = self.clock;
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let Some((start, end)) = tab.overview.span else {
            return;
        };
        let dated = clock.day_number(start) != clock.day_number((end - 1).max(start));
        let name = |at: Millis| {
            if dated {
                clock.date_time(at)
            } else {
                clock.time(at)
            }
        };
        let label = match (range.from, range.to) {
            (i64::MIN, None) => String::new(),
            (i64::MIN, Some(to)) => format!("until {}", name(to)),
            (from, None) => format!("since {}", name(from)),
            (from, Some(to)) => format!("{} to {}", name(from), name(to)),
        };
        end_around(tab);
        (tab.range, tab.range_label) = (range, label);
        tab.refilter(&self.link);
    }

    pub fn since(&mut self, at: Millis) {
        self.set_range(Selection { from: at, to: None });
    }

    pub fn until(&mut self, at: Millis) {
        self.set_range(Selection {
            from: i64::MIN,
            to: Some(at),
        });
    }

    pub fn preset(&mut self, at: usize) {
        self.modal = None;
        let Some((_, typed)) = PRESETS.get(at) else {
            return;
        };
        let newest = self
            .tab()
            .and_then(|tab| tab.overview.span)
            .map(|(start, end)| (end - 1).max(start));
        match *typed {
            "newest" | "before" => {
                let back = if *typed == "before" { DAY } else { 0 };
                let Some(newest) = newest else {
                    return;
                };
                let date = self.clock.date_time(newest - back);
                self.time_range(date.get(..10).unwrap_or_default());
            }
            typed => self.time_range(typed),
        }
    }

    pub fn copy_text(&mut self, wanted: &str) {
        match clipboard::copy(&text::for_copy(wanted)) {
            Ok(how) => self.say(format!("Copied{how}.")),
            Err(why) => self.fail(why),
        }
    }

    fn copy_lines(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let Some((from, to)) = tab.selected() else {
            return;
        };
        if tab.find(from).is_none() || tab.find(to).is_none() {
            return self.copy();
        }
        let held: Vec<&str> = tab
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Line { line, .. } if (from..=to).contains(&line.id) => Some(line.raw.as_ref()),
                _ => None,
            })
            .collect();
        let count = held.len();
        let joined = held.join("\n");
        tab.anchor = None;
        self.copied(&joined, count, count);
    }

    pub fn run_item(&mut self, picked: Item) {
        self.modal = None;
        match picked {
            Item::Run(action) => self.act(action),
            Item::Popup => self.detail(),
            Item::OnlyLevel(name) => self.only_level(&name),
            Item::ToggleLevel(name) => self.toggle_level(&name),
            Item::OnlyFile(file) => self.only_file(file),
            Item::ToggleFile(file) => self.toggle_file(file),
            Item::Field(name, value) => self.filter_field(&name, &value),
            Item::CopyValue(value) => self.copy_text(&value),
            Item::Jump(at) => self.jump_to_time(at),
            Item::Since(at) => self.since(at),
            Item::Until(at) => self.until(at),
        }
    }

    fn menu(&mut self, x: u16, y: u16, items: Vec<MenuItem>) {
        self.modal = Some(Modal::Menu { x, y, at: 0, items });
    }

    pub fn cursor_menu(&mut self) {
        let Some(tab) = self.tab() else {
            return;
        };
        let cursor = tab.cursor;
        let (x, y) = self
            .hits
            .area(&Spot::Row(cursor))
            .map_or((2, 4), |area| (area.x + area.width / 4, area.y + 1));
        self.line_menu(cursor, x, y);
    }

    pub fn line_menu(&mut self, index: usize, x: u16, y: u16) {
        let Some(tab) = self.tab() else {
            return;
        };
        let Some(Row::Line { line, .. }) = tab.row(index) else {
            return;
        };
        let line = line.clone();
        let open = keymap::Command::OpenLine;
        let mut items = vec![
            MenuItem {
                label: "Open the whole line".into(),
                key: self.keys.show(open),
                chord: self.keys.single(open),
                item: Item::Popup,
            },
            self.run(Action::Copy),
            self.run(Action::CopyLine),
        ];
        items.push(if tab.around.is_some() {
            let back = Item::Run(Action::Around);
            self.bound("Back to all lines", Action::Around, back)
        } else {
            self.run(Action::Around)
        });
        items.push(self.run(Action::Select));
        let levels = LevelSet::default();
        let level = line
            .severity
            .as_ref()
            .and_then(|severity| levels.resolve(severity))
            .map_or(OTHER_LEVEL.to_string(), |level| level.name.clone());
        let shown = if level.is_empty() { "Other" } else { &level };
        items.push(item(
            format!("Show only {shown} lines"),
            "",
            Item::OnlyLevel(level.clone()),
        ));
        items.push(item(
            format!("Hide {shown} lines"),
            "",
            Item::ToggleLevel(level.clone()),
        ));
        let files = file_rows(tab);
        if files.len() > 1
            && let Some((file, name, _)) = files.iter().find(|held| held.0 == line.id.file_id())
        {
            let name = fit_short(name, 30);
            items.push(item(format!("Show only {name}"), "", Item::OnlyFile(*file)));
            items.push(item(format!("Hide {name}"), "", Item::ToggleFile(*file)));
        }
        for (name, value) in line
            .fields
            .iter()
            .filter(|(name, value)| !pulse_core::about_message(name) && value.len() <= 60)
            .take(4)
        {
            let shown = fit_short(&format!("{name}={value}"), 34);
            items.push(item(
                format!("Only {shown}"),
                "",
                Item::Field(name.to_string(), value.to_string()),
            ));
        }
        self.menu(x, y, items);
    }

    pub fn level_menu(&mut self, name: &str, x: u16, y: u16) {
        let Some(tab) = self.tab() else {
            return;
        };
        let shown = if name.is_empty() { "Other" } else { name };
        let toggle = if tab.hidden_levels.contains(name) {
            format!("Show {shown} lines")
        } else {
            format!("Hide {shown} lines")
        };
        let items = vec![
            item(
                format!("Show only {shown} lines"),
                "Enter",
                Item::OnlyLevel(name.into()),
            ),
            item(toggle, "Space", Item::ToggleLevel(name.into())),
            item("Show all levels", "a", Item::Run(Action::AllLevels)),
        ];
        self.menu(x, y, items);
    }

    pub fn file_menu(&mut self, file: FileId, x: u16, y: u16) {
        let Some(tab) = self.tab() else {
            return;
        };
        let files = file_rows(tab);
        let Some((_, name, _)) = files.iter().find(|held| held.0 == file) else {
            return;
        };
        let name = fit_short(name, 30);
        let toggle = if tab.hidden_files.contains(&file) {
            format!("Show {name}")
        } else {
            format!("Hide {name}")
        };
        let items = vec![
            item(format!("Show only {name}"), "Enter", Item::OnlyFile(file)),
            item(toggle, "Space", Item::ToggleFile(file)),
            item("Show all files", "a", Item::Run(Action::AllFiles)),
        ];
        self.menu(x, y, items);
    }

    pub fn tab_menu(&mut self, index: usize, x: u16, y: u16) {
        if index >= self.tabs.len() {
            return;
        }
        self.current = index;
        self.screen = Screen::Logs;
        let items = vec![
            self.run(Action::Save),
            self.run(Action::LoadAll),
            self.run(Action::Reconnect),
            self.run(Action::Disconnect),
            self.run(Action::CloseTab),
        ];
        self.menu(x, y, items);
    }

    pub fn time_menu(&mut self, at: Millis, x: u16, y: u16) {
        let shown = self.clock.time(at);
        let items = vec![
            item(format!("Go to {shown}"), "", Item::Jump(at)),
            item(format!("Show from {shown}"), "", Item::Since(at)),
            item(format!("Show up to {shown}"), "", Item::Until(at)),
            self.run(Action::ClearTime),
        ];
        self.menu(x, y, items);
    }

    pub fn field_menu(&mut self, index: usize, x: u16, y: u16) {
        let Some((name, value)) = self.detail_fields.get(index).cloned() else {
            return;
        };
        let shown = fit_short(&format!("{name}={value}"), 34);
        let items = vec![
            item(
                format!("Only {shown}"),
                "Enter",
                Item::Field(name, value.clone()),
            ),
            item("Copy the value", "y", Item::CopyValue(value)),
        ];
        self.menu(x, y, items);
    }

    pub fn focus_next(&mut self, forward: bool) {
        let mut order = vec![Focus::Logs];
        if self.side_shown {
            order.extend([Focus::Levels, Focus::Files]);
        }
        if self.details_shown {
            order.push(Focus::Details);
        }
        let at = order
            .iter()
            .position(|held| *held == self.focus)
            .unwrap_or(0);
        let step = if forward { 1 } else { order.len() - 1 };
        self.focus = order[(at + step) % order.len()];
    }

    pub fn point(&mut self, spot: Option<Spot>, x: u16, y: u16) -> bool {
        let along = matches!(spot, Some(Spot::Timeline)) && x != self.pointer.0;
        let changed = spot != self.hover || along;
        self.hover = spot;
        self.pointer = (x, y);
        changed
    }

    pub fn double_click(&mut self, spot: &Spot) -> bool {
        let now = Instant::now();
        let double = self
            .clicked
            .as_ref()
            .is_some_and(|(at, last)| last == spot && now.duration_since(*at) < DOUBLE);
        self.clicked = (!double).then(|| (now, spot.clone()));
        double
    }

    pub fn scroll_bar(&mut self, y: u16) {
        let Some(bar) = self.hits.area(&Spot::Scrollbar) else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        if tab.length == 0 {
            return;
        }
        let at = y.clamp(bar.y, bar.bottom().saturating_sub(1)) - bar.y;
        let row = if at + 1 >= bar.height {
            tab.length - 1
        } else {
            usize::from(at) * tab.length / usize::from(bar.height)
        };
        tab.move_to(&self.link, row);
        tab.center = true;
    }

    pub fn open_browser(&mut self) {
        let start: PathBuf = self
            .tab()
            .and_then(|tab| {
                tab.sources
                    .iter()
                    .find(|(found, _)| found.origin == Origin::Computer)
                    .map(|(found, _)| PathBuf::from(&found.folder))
            })
            .or_else(|| env::current_dir().ok())
            .or_else(paths::home)
            .unwrap_or_else(|| "/".into());
        self.modal = Some(Modal::Browse(Box::new(Browser::new(
            start,
            self.files.as_ref(),
        ))));
    }

    pub fn browse_up(&mut self) {
        if let Some(Modal::Browse(browser)) = &mut self.modal
            && let Some(parent) = browser.parent()
        {
            browser.go(parent, self.files.as_ref());
        }
    }

    pub fn browse_activate(&mut self) {
        let Some(Modal::Browse(browser)) = &mut self.modal else {
            return;
        };
        if browser.is_path() {
            return self.browse_typed();
        }
        if let Some(entry) = browser.current() {
            match entry.kind {
                Kind::Up => self.browse_up(),
                Kind::Folder => {
                    let folder = browser.folder.join(&entry.name);
                    browser.go(folder, self.files.as_ref());
                }
                Kind::Log { .. } => self.browse_open(),
            }
        }
    }

    pub fn browse_typed(&mut self) {
        let Some(Modal::Browse(browser)) = &mut self.modal else {
            return;
        };
        if let Some(folder) = browser.typed_folder() {
            return browser.go(folder, self.files.as_ref());
        }
        let typed = browser.input.text().trim().to_string();
        match self.targets.want(&typed) {
            Ok(want) => {
                self.modal = None;
                self.open(Request::of(vec![want]));
            }
            Err(why) => self.fail(why),
        }
    }

    pub fn browse_open(&mut self) {
        let Some(Modal::Browse(browser)) = &self.modal else {
            return;
        };
        if browser.is_path() {
            return self.browse_typed();
        }
        let found = browser.found();
        if found.is_empty() {
            return match browser.current() {
                Some(entry) if matches!(entry.kind, Kind::Folder) => {
                    let path = browser.path(&entry.name);
                    self.modal = None;
                    self.open_text(&path);
                }
                _ => self.say("Tick a log, or choose a folder."),
            };
        }
        self.modal = None;
        let wants = found
            .into_iter()
            .map(|found| Want::Ready(Box::new(found)))
            .collect();
        self.open(Request::of(wants));
    }

    pub fn browse_folder(&mut self) {
        let Some(Modal::Browse(browser)) = &self.modal else {
            return;
        };
        let folder = browser.folder.to_string_lossy().into_owned();
        self.modal = None;
        self.open_text(&folder);
    }
}
