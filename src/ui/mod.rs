pub mod editor;
pub mod home;
pub mod list;
pub mod popups;
pub mod rows;
pub mod side;
pub mod strip;
pub mod text;
pub mod theme;
pub mod timeline;

use pulse_core::{MatchCount, Millis, OTHER_LEVEL, Status, set_label};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line as Shown, Span},
    widgets::{Paragraph, Wrap},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::action::Action,
    app::tab::{MARGINS, Tab},
    app::time,
    app::{App, Focus, Modal, Prompt, Screen, level_rows},
    input::hit::{Button, Spot},
    input::keymap::{self, COMMANDS, Command},
    input::keys::on_home,
    input::ring::{self, Zone},
    ui::popups::{field, prompt_line},
    ui::rows::{fit_short, folded},
    ui::strip::Strip,
    ui::text::{clean, compact, counted, grouped},
    ui::theme::{accent, bad, bold, dim, held, level_color, switched_on},
};

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width < 30 || area.height < 8 {
        app.hits.clear();
        app.ring.clear();
        app.scale = None;
        let small = Paragraph::new("Make the window bigger.").wrap(Wrap { trim: true });
        frame.render_widget(small, area);
        return;
    }
    screen(frame, app, area);
    if app
        .button
        .as_ref()
        .is_some_and(|button| !app.ring.contains(button))
    {
        app.button = None;
        screen(frame, app, area);
    }
    let mut popup = false;
    if let Some(mut shown) = app.modal.take() {
        popups::modal(frame, app, &mut shown, area);
        popup = !matches!(shown, Modal::Prompt { .. });
        app.modal = Some(shown);
    }
    if let Some(asked) = app.questions.pop_front() {
        popups::question(frame, app, &asked.1, area);
        app.questions.push_front(asked);
        popup = true;
    }
    if popup {
        app.ring = ring::popup_stops(&app.hits);
        let gone = |choice: &Spot| !app.ring.iter().any(|stop| &stop.spot == choice);
        if app.choice.as_ref().is_some_and(gone) {
            app.choice = None;
        }
    } else {
        app.choice = None;
    }
}

fn screen(frame: &mut Frame, app: &mut App, area: Rect) {
    app.hits.clear();
    app.scale = None;
    match app.screen {
        Screen::Home => home::home(frame, app, area),
        Screen::Logs => logs(frame, app, area),
    }
}

fn logs(frame: &mut Frame, app: &mut App, area: Rect) {
    let toolbar_rows = u16::from(area.height >= 12);
    let chart_rows = match area.height {
        0..12 => 0,
        12..22 => 1,
        _ => 3,
    };
    let typing_below = match &app.modal {
        Some(Modal::Prompt { kind, .. }) => {
            !matches!(kind, Prompt::Search { .. }) || toolbar_rows == 0
        }
        _ => false,
    };
    let below = footer(app, area.width, &hints(app, area.width));
    let below_rows = if typing_below { 1 } else { below.len() as u16 };
    let [top, tools, chart, body, bar, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(toolbar_rows),
        Constraint::Length(chart_rows),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(below_rows),
    ])
    .areas(area);

    app.side_fits = area.width >= 90;
    app.side_shown = app.sidebar && app.side_fits && app.tab().is_some();
    let (side_area, main) = if app.side_shown {
        let wide = side::width(app, area.width);
        let [left, right] =
            Layout::horizontal([Constraint::Length(wide), Constraint::Min(0)]).areas(body);
        (Some(left), right)
    } else {
        (None, body)
    };
    let beside = area.width >= 140;
    let under = !beside && body.height >= 22;
    app.details_beside = beside;
    app.details_fit = beside || under;
    app.details_shown = app.details && app.details_fit && app.tab().is_some();
    let (log_area, details_area) = match (app.details_shown, beside) {
        (false, _) => (main, None),
        (true, true) => {
            let wide = (area.width * 3 / 10).clamp(40, 66);
            let [left, right] =
                Layout::horizontal([Constraint::Min(0), Constraint::Length(wide)]).areas(main);
            (left, Some(right))
        }
        (true, false) => {
            let tall = (main.height / 3).clamp(8, 14);
            let [upper, lower] =
                Layout::vertical([Constraint::Min(0), Constraint::Length(tall)]).areas(main);
            (upper, Some(lower))
        }
    };
    let gone = match app.focus {
        Focus::Levels | Focus::Files => !app.side_shown,
        Focus::Details => !app.details_shown,
        Focus::Logs => false,
    };
    if gone {
        app.focus = Focus::Logs;
    }

    header(frame, app, top);
    let seen = list::list(frame, app, log_area);
    let (levels, files) =
        side_area.map_or_else(Default::default, |area| side::sidebar(frame, app, area));
    if let Some(area) = details_area {
        side::details(frame, app, area);
    }
    if chart_rows > 0 {
        timeline::timeline(frame, app, chart, seen);
    }
    if toolbar_rows > 0 {
        toolbar(frame, app, tools);
    }
    status(frame, app, bar);
    match &app.modal {
        Some(Modal::Prompt { kind, input }) if typing_below => {
            prompt_line(frame, bottom, *kind, input);
        }
        _ => frame.render_widget(Paragraph::new(below), bottom),
    }
    let areas = [
        (Zone::Logs, log_area),
        (Zone::Levels, levels),
        (Zone::Files, files),
        (Zone::Details, details_area.unwrap_or_default()),
        (Zone::Status, bar),
        (Zone::Header, top),
        (Zone::Tools, tools),
        (Zone::Chart, chart),
    ];
    app.ring = ring::stops(&app.hits, &areas, 0);
}

pub fn header(frame: &mut Frame, app: &mut App, area: Rect) {
    let zone = format!(" {} ", time::zone(app.clock));
    let names: Vec<String> = app
        .tabs
        .iter()
        .enumerate()
        .map(|(index, tab)| format!(" {} {} ", index + 1, fit_short(&tab.title, 28)))
        .collect();
    let logs = app.screen == Screen::Logs;
    let current = app.current;
    let focused = app.held(Zone::Header);
    let mut strip = Strip::new(area, &mut app.hits, app.hover.as_ref()).holding(focused.as_ref());
    strip.text(" ▂▇▃ ", accent());
    strip.text("PulseReader  ", bold());
    let room = strip.left().saturating_sub(zone.width() + 4);
    let style = |index: usize| {
        if logs && index == current {
            Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            dim()
        }
    };
    let wide: usize = names.iter().map(|name| name.width() + 3).sum();
    if wide <= room {
        for (index, name) in names.into_iter().enumerate() {
            strip.link(name, style(index), Spot::Tab(index));
            strip.link("× ", style(index), Spot::CloseTab(index));
            strip.gap(1);
        }
    } else if let Some(name) = names.get(current) {
        let count = format!(" of {} ", names.len());
        let name = fit_short(name, room.saturating_sub(count.width() + 10));
        strip.link(" ‹ ", bold(), Spot::Act(Action::PrevTab));
        strip.link(name, style(current), Spot::Tab(current));
        strip.link("× ", style(current), Spot::CloseTab(current));
        strip.text(count, dim());
        strip.link(" › ", bold(), Spot::Act(Action::NextTab));
    }
    strip.link(" + ", bold(), Spot::Act(Action::Open));
    let upto = usize::from(area.width).saturating_sub(zone.width());
    strip.filled(upto, Style::new());
    strip.link(zone, dim(), Spot::Act(Action::Utc));
    strip.render(frame);
}

struct Tool {
    label: String,
    on: bool,
    action: Action,
    keep: u8,
}

fn tools(app: &App, tab: &Tab) -> Vec<Tool> {
    let tool = |label: &str, on, action, keep| Tool {
        label: label.into(),
        on,
        action,
        keep,
    };
    let time = if tab.range_label.is_empty() {
        "Time: all ▾".to_string()
    } else {
        format!("Time: {} ▾", fit_short(&tab.range_label, 24))
    };
    let mut tools = vec![
        Tool {
            label: time,
            on: !tab.range_label.is_empty(),
            action: Action::Time,
            keep: 8,
        },
        tool(
            "Only matches",
            tab.search.only_matches,
            Action::OnlyMatches,
            5,
        ),
        tool("Follow", tab.follow, Action::Follow, 6),
    ];
    if !app.side_shown {
        tools.push(tool(
            "Levels",
            !tab.hidden_levels.is_empty(),
            Action::Levels,
            4,
        ));
        tools.push(tool(
            "Files",
            !tab.hidden_files.is_empty(),
            Action::Files,
            3,
        ));
    }
    tools.push(tool(
        "Columns",
        app.columns.hidden() > 0,
        Action::Columns,
        3,
    ));
    if app.details_fit {
        tools.push(tool("Details", app.details_shown, Action::Details, 1));
    }
    tools.push(tool("Open", false, Action::Open, 2));
    tools.push(tool("Commands", false, Action::Commands, 7));
    tools.push(tool("?", false, Action::Help, 9));
    tools
}

fn toolbar(frame: &mut Frame, app: &mut App, area: Rect) {
    const BOX: usize = 34;
    let Some(tab) = app.tab() else {
        return;
    };
    let mut shown = tools(app, tab);
    let width = |shown: &[Tool]| -> usize { shown.iter().map(|tool| tool.label.width() + 3).sum() };
    while width(&shown) + BOX > usize::from(area.width) && !shown.is_empty() {
        let least = shown
            .iter()
            .enumerate()
            .min_by_key(|(_, tool)| tool.keep)
            .map_or(0, |(at, _)| at);
        shown.remove(least);
    }
    let buttons = width(&shown) as u16;
    let [search, rest] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(buttons)]).areas(area);
    search_box(frame, app, search);
    let focused = app.held(Zone::Tools);
    let mut strip = Strip::new(rest, &mut app.hits, app.hover.as_ref()).holding(focused.as_ref());
    for tool in shown {
        strip.gap(1);
        strip.button(&tool.label, tool.on, Spot::Act(tool.action));
    }
    strip.render(frame);
}

fn search_box(frame: &mut Frame, app: &mut App, area: Rect) {
    let Some(tab) = app.tab() else {
        return;
    };
    let typed = app.typed_search();
    let backward = matches!(
        app.modal,
        Some(Modal::Prompt {
            kind: Prompt::Search {
                fresh: true,
                newer: false,
                ..
            },
            ..
        })
    );
    let search = typed.clone().unwrap_or_else(|| tab.search.clone());
    let found = match tab.counts.matches {
        _ if search.text.is_empty() => None,
        _ if tab.number != tab.drawn => Some(("searching…".to_string(), accent())),
        MatchCount::InvalidPattern => Some(("bad pattern".to_string(), bad())),
        MatchCount::Found(count) => Some((counted(count, "match"), accent())),
        _ => None,
    };
    let under = Style::new().add_modifier(Modifier::UNDERLINED);
    app.hits.add(area, Spot::SearchBox);
    let mut right: Vec<(String, Style, Option<Spot>)> = Vec::new();
    if let Some((found, style)) = found {
        right.push((format!("{found} "), style.patch(under), None));
    }
    if !search.text.is_empty() {
        for (label, action) in [
            (" ↑ ", Action::Older),
            (" ↓ ", Action::Newer),
            (" × ", Action::ClearSearch),
        ] {
            right.push((label.into(), bold().patch(under), Some(Spot::Act(action))));
        }
    }
    let switch = |on: bool| {
        if on {
            switched_on()
        } else {
            dim().patch(under)
        }
    };
    right.push((" .* ".into(), switch(search.regex), Some(Spot::RegexSwitch)));
    right.push((
        " Aa ".into(),
        switch(search.match_case),
        Some(Spot::CaseSwitch),
    ));
    let taken: usize = right.iter().map(|part| part.0.width()).sum();
    let left_width = usize::from(area.width).saturating_sub(taken);
    let left = Rect::new(area.x, area.y, left_width as u16, 1);
    let tail = Rect::new(area.x + left.width, area.y, area.width - left.width, 1);
    let lead = match (search.regex, backward) {
        (true, false) => " regex / ",
        (true, true) => " regex ? ",
        (false, false) => " / ",
        (false, true) => " ? ",
    };
    if let Some(Modal::Prompt { input, .. }) = app.modal.as_ref()
        && typed.is_some()
    {
        field(frame, left, lead, input, false, "");
        frame.buffer_mut().set_style(left, under);
    } else {
        let mut strip = Strip::new(left, &mut app.hits, None);
        strip.text(lead, accent().patch(under));
        let room = strip.left();
        if search.text.is_empty() {
            let placeholder = "search words, or level=error status>=500";
            let shown = fit_short(placeholder, room);
            strip.text(shown, dim().patch(under));
        } else {
            strip.text(fit_short(&search.text, room), under);
        }
        strip.filled(left_width, under);
        strip.render(frame);
        if app.hover == Some(Spot::SearchBox) {
            frame
                .buffer_mut()
                .set_style(left, Style::new().add_modifier(Modifier::BOLD));
        }
    }
    let focused = app.held(Zone::Tools);
    if focused == Some(Spot::SearchBox) {
        frame.buffer_mut().set_style(left, held());
    }
    let mut strip = Strip::new(tail, &mut app.hits, app.hover.as_ref()).holding(focused.as_ref());
    for (text, style, spot) in right {
        match spot {
            Some(spot) => strip.link(text, style, spot),
            None => strip.text(text, style),
        }
    }
    strip.render(frame);
}

pub fn connections(app: &App, tab: &Tab) -> Vec<String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as Millis);
    let mut told: Vec<String> = Vec::new();
    for source in app.workspace.sources_of(tab.project) {
        let place = match &source.location {
            pulse_core::Location::Server(name) | pulse_core::Location::Cloud(name) => tab
                .sources
                .iter()
                .find(|(found, _)| found.origin.location() == source.location)
                .and_then(|(found, _)| found.origin.label())
                .unwrap_or(name),
            pulse_core::Location::ThisComputer => set_label(&source.name),
        };
        let what = match tab.status.get(&source.id) {
            Some(Status::Disconnected) => "disconnected, click or r to reconnect".into(),
            Some(Status::Retrying { at }) => {
                format!("retrying in {}s", ((at - now).max(0) + 999) / 1_000)
            }
            Some(Status::Failed(_)) => "failed".into(),
            _ => continue,
        };
        let entry = format!("{}: {what}", clean(place));
        if !told.contains(&entry) {
            told.push(entry);
        }
    }
    told
}

type Chip = (String, Style, Option<Spot>);

fn chips(app: &App, tab: &Tab) -> (Vec<Chip>, Vec<Chip>) {
    let base = Style::new().add_modifier(Modifier::REVERSED);
    let tint = |color: Color| base.fg(color);
    let act = |action| Some(Spot::Act(action));
    let mut left: Vec<Chip> = Vec::new();
    if !tab.ready {
        left.push(("Reading…".into(), base, None));
    } else {
        let at = if tab.length == 0 { 0 } else { tab.cursor + 1 };
        let mut place = format!("{} of {}", grouped(at), grouped(tab.length));
        if tab.length < tab.total {
            place.push_str(&format!(" shown, {} in all", compact(tab.total)));
        }
        left.push((place, base, None));
    }
    if tab.loading_earlier {
        left.push(("loading older lines…".into(), tint(Color::Yellow), None));
    }
    if tab.ready && tab.number != tab.drawn {
        let doing = if tab.search.text.is_empty() {
            "filtering…"
        } else {
            "searching…"
        };
        left.push((doing.into(), tint(Color::Yellow), None));
    }
    if tab.anchor.is_some() {
        left.push((
            "lines selected, y copies".into(),
            tint(Color::Blue),
            act(Action::Copy),
        ));
    }
    if tab.around.is_none() {
        if tab.search.only_matches {
            left.push(("only matches ×".into(), base, act(Action::OnlyMatches)));
        }
        if !tab.range_label.is_empty() {
            let shown = format!("{} ×", clean(&tab.range_label));
            left.push((shown, tint(Color::Cyan), act(Action::ClearTime)));
        }
    } else if let Some(around) = tab.around {
        let near = format!(
            "{} around {} ×",
            MARGINS[around.step].1,
            app.clock.time(around.at)
        );
        left.push((near, tint(Color::Cyan), act(Action::Around)));
    }
    let rows = level_rows(tab);
    if app.side_shown {
        let hidden = rows
            .iter()
            .filter(|row| tab.hidden_levels.contains(&row.name))
            .count();
        if hidden > 0 {
            let shown = format!("{} hidden ×", counted(hidden, "level"));
            left.push((shown, base, act(Action::AllLevels)));
        }
    } else {
        for row in rows {
            let hidden = tab.hidden_levels.contains(&row.name);
            if row.count == 0 && !hidden {
                continue;
            }
            let color = match row.name.as_str() {
                OTHER_LEVEL => Color::Gray,
                name => level_color(name),
            };
            let chip = if hidden {
                (format!("{} hidden", row.label), base)
            } else {
                (format!("{} {}", row.label, compact(row.count)), tint(color))
            };
            left.push((chip.0, chip.1, Some(Spot::Level(row.name))));
        }
    }
    if !tab.hidden_files.is_empty() {
        let shown = format!("{} hidden ×", counted(tab.hidden_files.len(), "file"));
        left.push((shown, base, act(Action::AllFiles)));
    }
    if app.columns.hidden() > 0 {
        let shown = format!("{} hidden ×", counted(app.columns.hidden(), "column"));
        left.push((shown, base, act(Action::AllColumns)));
    }
    let mut right: Vec<Chip> = connections(app, tab)
        .into_iter()
        .map(|text| (text, tint(Color::Red), act(Action::Reconnect)))
        .collect();
    let live = tab
        .status
        .values()
        .any(|status| *status == Status::Following);
    let fresh = (tab.overview.arrived - tab.left_at).max(0) as usize;
    let state = match (tab.follow, live) {
        (true, true) => Some(("following".to_string(), tint(Color::Green))),
        (true, false) => Some(("at the end".to_string(), base)),
        (false, _) if fresh > 0 => Some((
            format!("{} new, click to follow", compact(fresh)),
            tint(Color::Yellow),
        )),
        (false, true) => Some(("paused".to_string(), base)),
        (false, false) => Some(("go to the end ↓".to_string(), base)),
    };
    if let Some((text, style)) = state {
        right.push((text, style, act(Action::Follow)));
    }
    (left, right)
}

fn status(frame: &mut Frame, app: &mut App, area: Rect) {
    let Some(tab) = app.tab() else {
        return;
    };
    let (left, right) = chips(app, tab);
    let base = Style::new().add_modifier(Modifier::REVERSED);
    let wide: usize = right.iter().map(|chip| chip.0.width() + 2).sum();
    let width = usize::from(area.width);
    let focused = app.held(Zone::Status);
    let mut strip = Strip::new(area, &mut app.hits, app.hover.as_ref()).holding(focused.as_ref());
    strip.text(" ", base);
    for (at, (text, style, spot)) in left.into_iter().enumerate() {
        if at > 0 && strip.used() + text.width() + 2 + wide > width {
            continue;
        }
        match spot {
            Some(spot) => strip.link(text, style, spot),
            None => strip.text(text, style),
        }
        strip.text("  ", base);
    }
    strip.filled(width.saturating_sub(wide), base);
    for (text, style, spot) in right {
        match spot {
            Some(spot) => strip.link(text, style, spot),
            None => strip.text(text, style),
        }
        strip.text("  ", base);
    }
    strip.render(frame);
}

fn fitted(parts: &[(String, u8)], width: usize) -> String {
    let mut parts: Vec<(&str, u8)> = parts.iter().map(|part| (part.0.as_str(), part.1)).collect();
    let wide =
        |parts: &[(&str, u8)]| -> usize { parts.iter().map(|part| part.0.width() + 2).sum() };
    while parts.len() > 1 && wide(&parts) > width {
        let least = parts
            .iter()
            .enumerate()
            .min_by_key(|(_, part)| part.1)
            .map_or(0, |(at, _)| at);
        parts.remove(least);
    }
    let texts: Vec<&str> = parts.iter().map(|part| part.0).collect();
    texts.join("  ")
}

fn hints(app: &App, width: u16) -> String {
    let button = app.button.as_ref().filter(|_| app.modal.is_none());
    let keys = &app.keys;
    let pair = |one, other| keys.together(&[one, other]);
    let act = |action| keys.hint(action);
    let one = |command| keys.show(command);
    let parts: Vec<(String, String, u8)> = if app.typing_search() {
        vec![
            ("Enter".into(), "keeps it".into(), 9),
            ("Esc".into(), "cancels".into(), 8),
            ("↑↓".into(), "step through matches".into(), 7),
            ("Ctrl-R".into(), "regex".into(), 6),
            ("Ctrl-T".into(), "case".into(), 5),
        ]
    } else if button.is_some_and(|button| button.zone == Zone::Chart) {
        vec![
            (pair(Command::Left, Command::Right), "move".into(), 8),
            ("Enter".into(), "go there".into(), 9),
            (act(Action::Select), "select a range".into(), 7),
            (one(Command::NextSection), "next".into(), 6),
            ("Esc".into(), "back".into(), 5),
        ]
    } else if button.is_some() {
        vec![
            ("Enter".into(), "press".into(), 9),
            (one(Command::NextSection), "next".into(), 8),
            (one(Command::PrevSection), "back".into(), 6),
            (pair(Command::Left, Command::Right), "beside".into(), 5),
            ("Esc".into(), "back".into(), 7),
        ]
    } else {
        let mover = pair(Command::Down, Command::Up);
        match app.focus {
            Focus::Logs => vec![
                (act(Action::Help), "help".into(), 9),
                (
                    pair(Command::SearchNewer, Command::SearchOlder),
                    "search".into(),
                    7,
                ),
                (one(Command::OpenLine), "open line".into(), 4),
                (act(Action::Menu), "actions".into(), 3),
                (one(Command::NextSection), "sections".into(), 5),
                (one(Command::Colon), "command".into(), 6),
                (act(Action::Quit), "quit".into(), 8),
            ],
            Focus::Levels | Focus::Files => vec![
                (mover, "move".into(), 5),
                ("Space".into(), "show or hide".into(), 8),
                ("Enter".into(), "only this one".into(), 7),
                ("a".into(), "show all".into(), 6),
                ("Esc".into(), "back to logs".into(), 9),
            ],
            Focus::Details => vec![
                (mover, "choose a field".into(), 7),
                ("Enter".into(), "show only lines with it".into(), 8),
                (act(Action::Copy), "copy it".into(), 6),
                ("Esc".into(), "back to logs".into(), 9),
            ],
        }
    };
    let parts: Vec<(String, u8)> = parts
        .into_iter()
        .filter(|(key, _, _)| !key.is_empty())
        .map(|(key, what, rank)| (format!("{key} {what}"), rank))
        .collect();
    let taken = button
        .filter(|button| button.zone != Zone::Chart)
        .and_then(|button| describe(app, &button.spot, false))
        .map_or(0, |told| told.width() + 3);
    fitted(&parts, usize::from(width).saturating_sub(taken))
}

fn waiting_for(app: &App) -> Option<String> {
    if app.modal.is_some() {
        return None;
    }
    if let Some(count) = app.yanking {
        let copy = app.keys.hint(Action::Copy);
        return Some(format!("{count}{copy}…  {copy} copies {count} lines"));
    }
    if app.pending.is_empty() {
        return None;
    }
    let count = app
        .count
        .map_or_else(String::new, |count| count.to_string());
    let typed = app.pending.len();
    let rest = |at: usize| {
        app.keys
            .at(at)
            .iter()
            .find(|keys| keys.len() > typed && keys.starts_with(&app.pending))
            .map(|keys| keymap::shown(&keys[typed..]))
    };
    let mut parts = Vec::new();
    let mut levels = Vec::new();
    for (at, entry) in COMMANDS.iter().enumerate() {
        if app.screen == Screen::Home && !on_home(entry.command) {
            continue;
        }
        let Some(rest) = rest(at) else {
            continue;
        };
        match entry.command {
            Command::Level(_) => levels.push(rest),
            _ => parts.push(format!("{rest} {}", entry.short)),
        }
    }
    match levels.as_slice() {
        [first, .., last, other] => parts.push(format!("{first}-{last} {other} level")),
        rest => parts.extend(rest.iter().map(|key| format!("{key} level"))),
    }
    if parts.is_empty() {
        return None;
    }
    let started = keymap::shown(&app.pending);
    Some(format!("{count}{started}…  {}", parts.join("  ")))
}

fn level_name(name: &str) -> &str {
    if name == OTHER_LEVEL { "other" } else { name }
}

fn with_key(name: &str, key: String) -> String {
    if key.is_empty() {
        name.into()
    } else {
        format!("{name} ({key})")
    }
}

fn match_key(app: &App, same_way: bool) -> String {
    app.keys.show(if same_way {
        Command::NextMatch
    } else {
        Command::PrevMatch
    })
}

fn describe(app: &App, spot: &Spot, pointed: bool) -> Option<String> {
    let also = |text: &str, more: &str| {
        if pointed {
            format!("{text}, {more}")
        } else {
            text.to_string()
        }
    };
    let newer = app.tab().is_some_and(|tab| tab.search.newer);
    let told = match spot {
        Spot::Row(_) => {
            "Click selects, drag selects more, double-click opens, right-click for actions".into()
        }
        Spot::Level(name) => format!("Hide or show {} lines", level_name(name)),
        Spot::OnlyLevel(name) => format!("Show only {} lines", level_name(name)),
        Spot::File(_) => also("Hide or show this file", "right-click for more"),
        Spot::OnlyFile(_) => "Show only this file".into(),
        Spot::Field(_) => "Show only lines with this value".into(),
        Spot::Scrollbar => "Click or drag to move through the log".into(),
        Spot::Act(Action::Older) => with_key("Older match", match_key(app, !newer)),
        Spot::Act(Action::Newer) => with_key("Newer match", match_key(app, newer)),
        Spot::Act(Action::Utc) => with_key(
            "Switch between local time and UTC",
            app.keys.hint(Action::Utc),
        ),
        Spot::Act(action) => with_key(action.name(), app.keys.hint(*action)),
        Spot::Tab(_) => also("Switch to this tab", "right-click for more"),
        Spot::CloseTab(_) => with_key("Close this tab", app.keys.hint(Action::CloseTab)),
        Spot::RegexSwitch => "Regular expression search (Ctrl-R while typing)".into(),
        Spot::CaseSwitch => "Match upper and lower case (Ctrl-T while typing)".into(),
        Spot::SearchBox if !app.typing_search() => {
            let newer = app.keys.show(Command::SearchNewer);
            let older = app.keys.show(Command::SearchOlder);
            match (newer.is_empty(), older.is_empty()) {
                (false, false) => format!("Search ({newer} newer, {older} older)"),
                _ => "Search".into(),
            }
        }
        Spot::Button(Button::Accept) => "Open what’s typed".into(),
        Spot::Button(Button::Folder) => "Browse folders (b)".into(),
        Spot::DeleteSaved(_) => "Delete this saved project (d)".into(),
        _ => return None,
    };
    Some(told)
}

pub fn footer(app: &App, width: u16, hints: &str) -> Vec<Shown<'static>> {
    let focused = app
        .button
        .as_ref()
        .filter(|button| app.modal.is_none() && button.zone != Zone::Chart)
        .and_then(|button| describe(app, &button.spot, false));
    if let Some(busy) = app.busy() {
        vec![Shown::from(vec![
            Span::styled(format!(" {busy}"), accent()),
            Span::styled("  Esc stops", dim()),
        ])]
    } else if let Some(waiting) = waiting_for(app) {
        vec![Shown::styled(format!(" {waiting}"), accent())]
    } else if let Some(notice) = &app.notice {
        let style = if notice.bad { bad() } else { accent() };
        folded(
            &clean(&notice.text),
            usize::from(width.saturating_sub(2)).max(1),
        )
        .into_iter()
        .take(3)
        .map(|line| Shown::styled(format!(" {line}"), style))
        .collect()
    } else if let Some(told) = focused {
        vec![Shown::from(vec![
            Span::raw(format!(" {told}   ")),
            Span::styled(hints.to_string(), dim()),
        ])]
    } else if let Some(told) = app
        .hover
        .as_ref()
        .and_then(|spot| describe(app, spot, true))
    {
        vec![Shown::from(format!(" {told}"))]
    } else if let Some(count) = app.count.filter(|_| app.modal.is_none()) {
        vec![Shown::from(vec![
            Span::styled(format!(" {count}…  "), accent()),
            Span::styled(hints.to_string(), dim()),
        ])]
    } else {
        vec![Shown::styled(format!(" {hints}"), dim())]
    }
}
