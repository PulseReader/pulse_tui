use pulse_core::{LevelSet, Line, Location, Row, Severity, set_label};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line as Shown, Span},
    widgets::{Block, Paragraph},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::action::Action,
    app::{App, Focus, file_rows, level_rows},
    input::hit::Spot,
    input::ring::Zone,
    ui::list::file_names,
    ui::rows::{fit, fit_name, wrapped},
    ui::strip::Strip,
    ui::text::{clean, counted, grouped},
    ui::theme::{accent, bold, border, dim, hovered, level_color, pressed, selected},
};

pub fn width(app: &App, area: u16) -> u16 {
    let longest = app.tab().map_or(0, |tab| {
        file_names(app, tab)
            .values()
            .map(|name| name.width())
            .max()
            .unwrap_or(0)
    });
    let wanted = (longest + 16).clamp(24, 36) as u16;
    wanted.min(area / 4).max(22)
}

pub fn sidebar(frame: &mut Frame, app: &mut App, area: Rect) -> (Rect, Rect) {
    let Some(tab) = app.tab() else {
        return Default::default();
    };
    let levels = level_rows(tab).len() as u16 + 2;
    let [top, bottom] =
        Layout::vertical([Constraint::Length(levels), Constraint::Min(0)]).areas(area);
    levels_panel(frame, app, top);
    if bottom.height >= 3 {
        files_panel(frame, app, bottom);
    }
    (top, bottom)
}

struct Entry {
    on: bool,
    name: String,
    style: Style,
    count: String,
    empty: bool,
}

fn entry(
    frame: &mut Frame,
    app: &mut App,
    row: Rect,
    shown: Entry,
    at_cursor: bool,
    spot: Spot,
    only: Spot,
) {
    let over = app.hover.as_ref() == Some(&spot) || app.hover.as_ref() == Some(&only);
    app.hits.add(row, spot);
    let width = usize::from(row.width);
    let right = if over { 6 } else { shown.count.width() + 1 };
    let room = width.saturating_sub(4 + right);
    let base = if at_cursor {
        selected()
    } else if over {
        hovered()
    } else {
        Style::new()
    };
    let quiet = !shown.on || shown.empty;
    let mark = if shown.on { "[x] " } else { "[ ] " };
    let name_style = match (at_cursor, quiet) {
        (true, _) => base,
        (false, true) => base.patch(dim()),
        (false, false) => base.patch(shown.style),
    };
    let mut strip = Strip::new(row, &mut app.hits, app.hover.as_ref());
    strip.text(mark, base);
    strip.text(fit_name(&shown.name, room), name_style);
    if over {
        strip.text(" ", base);
        let style = if app.hover.as_ref() == Some(&only) {
            pressed()
        } else {
            accent().add_modifier(ratatui::style::Modifier::REVERSED)
        };
        strip.link("only ", style, only);
    } else {
        strip.filled(width.saturating_sub(shown.count.width()), base);
        let style = if at_cursor { base } else { base.patch(dim()) };
        strip.text(shown.count, style);
    }
    strip.render(frame);
}

fn levels_panel(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.panel_focused(Focus::Levels);
    let Some(tab) = app.tab() else {
        return;
    };
    let rows = level_rows(tab);
    let hidden: Vec<bool> = rows
        .iter()
        .map(|row| tab.hidden_levels.contains(&row.name))
        .collect();
    let off = hidden.iter().filter(|off| **off).count();
    let title = match off {
        0 => " Levels ".to_string(),
        off => format!(" Levels · {off} hidden "),
    };
    let block = Block::bordered()
        .border_style(border(focused))
        .title(Span::styled(title, bold()));
    let inside = block.inner(area);
    frame.render_widget(block, area);
    app.hits.add(area, Spot::LevelPanel);
    app.level_at = app.level_at.min(rows.len().saturating_sub(1));
    for (at, (row, off)) in rows.into_iter().zip(hidden).enumerate() {
        if at >= usize::from(inside.height) {
            break;
        }
        let line = Rect::new(inside.x, inside.y + at as u16, inside.width, 1);
        let shown = Entry {
            on: !off,
            style: Style::new().fg(level_color(&row.name)),
            count: grouped(row.count),
            empty: row.count == 0,
            name: row.label,
        };
        entry(
            frame,
            app,
            line,
            shown,
            focused && at == app.level_at,
            Spot::Level(row.name.clone()),
            Spot::OnlyLevel(row.name),
        );
    }
}

fn files_panel(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.panel_focused(Focus::Files);
    let Some(tab) = app.tab() else {
        return;
    };
    let names = file_names(app, tab);
    let files: Vec<_> = file_rows(tab)
        .into_iter()
        .map(|(file, _, lines)| (file, lines, !tab.hidden_files.contains(&file)))
        .collect();
    let off = files.iter().filter(|file| !file.2).count();
    let title = match off {
        0 => " Files ".to_string(),
        off => format!(" Files · {off} hidden "),
    };
    let visible = usize::from(area.height.saturating_sub(2));
    let count = files.len();
    app.file_at = app.file_at.min(count.saturating_sub(1));
    app.file_top = app.file_top.min(count.saturating_sub(visible));
    if focused {
        if app.reveal {
            app.file_top = app
                .file_top
                .clamp((app.file_at + 1).saturating_sub(visible), app.file_at);
            app.reveal = false;
        } else {
            let last = (app.file_top + visible).saturating_sub(1).max(app.file_top);
            app.file_at = app.file_at.clamp(app.file_top, last);
        }
    }
    let mut block = Block::bordered()
        .border_style(border(focused))
        .title(Span::styled(title, bold()));
    if count > visible && visible > 0 {
        let range = format!(
            " {}–{} of {count} ",
            app.file_top + 1,
            (app.file_top + visible).min(count)
        );
        block = block.title_bottom(Shown::styled(range, dim()).right_aligned());
    }
    let inside = block.inner(area);
    frame.render_widget(block, area);
    app.hits.add(area, Spot::FilePanel);
    for (row, (file, lines, on)) in files
        .into_iter()
        .enumerate()
        .skip(app.file_top)
        .take(visible)
    {
        let line = Rect::new(
            inside.x,
            inside.y + (row - app.file_top) as u16,
            inside.width,
            1,
        );
        let shown = Entry {
            on,
            name: names.get(&file).cloned().unwrap_or_default(),
            style: Style::new(),
            count: grouped(lines),
            empty: lines == 0,
        };
        entry(
            frame,
            app,
            line,
            shown,
            focused && row == app.file_at,
            Spot::File(file),
            Spot::OnlyFile(file),
        );
    }
}

pub struct About {
    pub rows: Vec<(Shown<'static>, Option<Spot>)>,
    pub aside: Vec<Shown<'static>>,
    pub fields: Vec<(String, String)>,
}

fn columns(width: u16) -> u16 {
    (width * 2 / 5).clamp(34, 48)
}

pub fn about(app: &App, line: &Line, width: usize, aside: Option<usize>) -> About {
    let millis = (line.id.at + app.clock.offset).rem_euclid(1_000);
    let levels = LevelSet::default();
    let level = line.severity.as_ref().map(|severity| {
        let written = match severity {
            Severity::Name(name) => clean(name).into_owned(),
            Severity::Number(number) => number.to_string(),
        };
        match levels.resolve(severity) {
            Some(level) if !level.name.eq_ignore_ascii_case(&written) => (
                format!("{} ({written})", level.name),
                Some(Spot::OnlyLevel(level.name.clone())),
            ),
            Some(level) => (
                level.name.clone(),
                Some(Spot::OnlyLevel(level.name.clone())),
            ),
            None => (written, None),
        }
    });
    let file = app
        .tab()
        .into_iter()
        .flat_map(file_rows)
        .find(|file| file.0 == line.id.file_id())
        .map(|file| file.1.to_string());
    let place = app.workspace.source(line.id.source).map(|source| {
        let name = file.unwrap_or_else(|| set_label(&source.name).into());
        let folder = source.folder.trim_end_matches('/');
        let path = match (&source.location, folder) {
            (Location::Cloud(_), "") => name,
            _ => format!("{folder}/{name}"),
        };
        match &source.location {
            Location::Server(server) => format!("{server}:{path}"),
            Location::ThisComputer => path,
            Location::Cloud(bucket) => app
                .workspace
                .buckets
                .iter()
                .find(|held| &held.name == bucket)
                .map_or_else(|| format!("{bucket} {path}"), |held| held.address(&path)),
        }
    });
    let several = app.tab().map_or(0, |tab| file_rows(tab).len()) > 1;
    let fields: Vec<(String, String)> = line
        .fields
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    let mut facts: Vec<(String, String, Option<Spot>)> = vec![(
        "time".into(),
        format!("{}.{millis:03}", app.clock.date_time(line.id.at)),
        None,
    )];
    facts.extend(level.map(|(level, spot)| ("level".into(), level, spot)));
    facts.extend(place.map(|place| {
        let spot = several.then(|| Spot::OnlyFile(line.id.file_id()));
        ("file".into(), clean(&place).into_owned(), spot)
    }));
    facts.extend(fields.iter().enumerate().map(|(at, (name, value))| {
        (
            clean(name).into_owned(),
            clean(value).into_owned(),
            Some(Spot::Field(at)),
        )
    }));
    let widest = facts
        .iter()
        .map(|(name, ..)| name.width())
        .max()
        .unwrap_or(0)
        .min(18);
    let mut rows = Vec::new();
    for (name, value, spot) in facts {
        let room = width.saturating_sub(widest + 2).max(10);
        let color = if matches!(spot, Some(Spot::Field(_))) {
            Style::new().fg(ratatui::style::Color::Cyan)
        } else {
            Style::new()
        };
        for (index, spans) in wrapped(vec![Span::styled(value, color)], room)
            .into_iter()
            .take(8)
            .enumerate()
        {
            let name = if index == 0 { name.as_str() } else { "" };
            let mut line = vec![Span::styled(format!("{}  ", fit(name, widest)), dim())];
            line.extend(spans);
            rows.push((Shown::from(line), spot.clone()));
        }
    }
    let said_width = aside.unwrap_or(width).max(10);
    let mut said: Vec<Shown<'static>> = Vec::new();
    let mut block = |heading: &str, text: &str| {
        if !said.is_empty() {
            said.push(Shown::default());
        }
        said.push(Shown::styled(heading.to_string(), bold()));
        for part in text.lines().take(500) {
            let part = clean(part).into_owned();
            said.extend(
                wrapped(vec![Span::raw(part)], said_width)
                    .into_iter()
                    .map(Shown::from),
            );
        }
    };
    block("message", &line.message);
    if *line.raw != *line.message {
        block("as written", &line.raw);
    }
    if aside.is_none() {
        rows.push((Shown::default(), None));
        rows.extend(said.drain(..).map(|line| (line, None)));
    }
    About {
        rows,
        aside: said,
        fields,
    }
}

pub fn facts(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    about: About,
    top: usize,
    chosen: Option<&Spot>,
) -> usize {
    let height = usize::from(area.height);
    let longest = about.rows.len().max(about.aside.len());
    let top = top.min(longest.saturating_sub(height));
    let (area, beside) = if about.aside.is_empty() {
        (area, None)
    } else {
        let [left, _, right] = Layout::horizontal([
            Constraint::Length(columns(area.width)),
            Constraint::Length(2),
            Constraint::Min(0),
        ])
        .areas(area);
        (left, Some(right))
    };
    let from = top.min(about.rows.len().saturating_sub(height));
    let mut lines = Vec::new();
    for (row, (mut line, spot)) in about.rows.into_iter().skip(from).take(height).enumerate() {
        if let Some(spot) = spot {
            let at = Rect::new(area.x, area.y + row as u16, area.width, 1);
            let picked = chosen == Some(&spot);
            if picked {
                line = line.patch_style(selected());
                line.spans
                    .iter_mut()
                    .for_each(|span| span.style = selected());
            } else if app.hover.as_ref() == Some(&spot) {
                line.spans
                    .iter_mut()
                    .for_each(|span| span.style = span.style.patch(hovered()));
            }
            app.hits.add(at, spot);
        }
        lines.push(line);
    }
    frame.render_widget(Paragraph::new(lines), area);
    if let Some(beside) = beside {
        let from = top.min(about.aside.len().saturating_sub(height));
        let said: Vec<_> = about.aside.into_iter().skip(from).take(height).collect();
        frame.render_widget(Paragraph::new(said), beside);
    }
    app.detail_fields = about.fields;
    top
}

pub fn buttons(frame: &mut Frame, app: &mut App, area: Rect, close: bool, held: Option<Spot>) {
    let around = app.tab().is_some_and(|tab| tab.around.is_some());
    let mut strip = Strip::new(area, &mut app.hits, app.hover.as_ref()).holding(held.as_ref());
    strip.button("Copy", false, Spot::Act(Action::Copy));
    strip.gap(1);
    strip.button("Copy raw", false, Spot::Act(Action::CopyLine));
    strip.gap(1);
    strip.button("Around", around, Spot::Act(Action::Around));
    if close {
        strip.gap(1);
        strip.button(
            "Close",
            false,
            Spot::Button(crate::input::hit::Button::Close),
        );
    }
    strip.render(frame);
}

pub fn details(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.panel_focused(Focus::Details);
    let line = app.tab().and_then(|tab| match tab.row(tab.cursor) {
        Some(Row::Line { line, .. }) => Some(line.clone()),
        _ => None,
    });
    let chosen = app
        .tab()
        .and_then(|tab| tab.anchor.and_then(|_| tab.selected()));
    let count = chosen.and_then(|(from, to)| {
        let tab = app.tab()?;
        let held = tab.find(from).zip(tab.find(to))?;
        Some(held.1.saturating_sub(held.0) + 1)
    });
    let title = match (chosen, count) {
        (Some(_), Some(count)) => format!(" Details · {} selected ", counted(count, "line")),
        (Some(_), None) => " Details · lines selected ".to_string(),
        _ => " Details ".to_string(),
    };
    let block = Block::bordered()
        .border_style(border(focused))
        .title(Span::styled(title, bold()));
    let inside = block.inner(area);
    frame.render_widget(block, area);
    app.hits.add(area, Spot::DetailPanel);
    let inside = Rect::new(
        inside.x + 1,
        inside.y,
        inside.width.saturating_sub(2),
        inside.height,
    );
    let Some(line) = line else {
        app.detail_fields.clear();
        frame.render_widget(
            Paragraph::new(Shown::styled("Select a line to see it here.", dim())),
            inside,
        );
        return;
    };
    if app.detail_line != Some(line.id) {
        app.detail_line = Some(line.id);
        (app.detail_top, app.detail_at) = (0, 0);
    }
    let [body, foot] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inside);
    let shown = if body.width >= 70 && body.height < 20 {
        let left = columns(body.width);
        let right = usize::from(body.width - left - 2);
        about(app, &line, left.into(), Some(right))
    } else {
        about(app, &line, body.width.into(), None)
    };
    app.detail_at = app.detail_at.min(shown.fields.len().saturating_sub(1));
    if focused && app.reveal {
        let row = shown
            .rows
            .iter()
            .position(|(_, spot)| *spot == Some(Spot::Field(app.detail_at)));
        if let Some(row) = row {
            let height = usize::from(body.height);
            app.detail_top = app.detail_top.clamp((row + 1).saturating_sub(height), row);
        }
        app.reveal = false;
    }
    let chosen = focused.then_some(Spot::Field(app.detail_at));
    app.detail_top = facts(frame, app, body, shown, app.detail_top, chosen.as_ref());
    let held = app.held(Zone::Details);
    buttons(frame, app, foot, false, held);
}
