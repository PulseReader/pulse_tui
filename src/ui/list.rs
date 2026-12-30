use std::{
    collections::{HashMap, HashSet},
    mem,
};

use pulse_core::{Clock, FileId, LevelSet, Location, Millis, Row, Status};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line as Shown, Span},
    widgets::{Block, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::action::Action,
    app::tab::Tab,
    app::{App, Focus, file_rows, label},
    input::hit::Spot,
    ui::rows::{Column, Look, wrapped},
    ui::text::clean,
    ui::theme::{accent, bold, border, dim, hovered, matched, resting, selected},
};

pub fn file_names(app: &App, tab: &Tab) -> HashMap<FileId, String> {
    let server = |file: FileId| match app.workspace.source(file.source).map(|s| &s.location) {
        Some(Location::Server(name)) => Some(name.as_str()),
        _ => None,
    };
    let files = file_rows(tab);
    let servers: HashSet<Option<&str>> = files.iter().map(|file| server(file.0)).collect();
    files
        .iter()
        .map(|(file, name, _)| {
            let held = tab
                .sources
                .iter()
                .filter_map(|(found, _)| found.server.as_ref())
                .find(|held| Some(held.name.as_str()) == server(*file));
            let name = match held {
                Some(held) if servers.len() > 1 => format!("{}:{name}", label(held)),
                _ => name.to_string(),
            };
            (*file, clean(&name).into_owned())
        })
        .collect()
}

fn several_days(clock: Clock, tab: &Tab) -> bool {
    let day = |at: Millis| clock.day_number(at);
    let span = tab.overview.span;
    let mut shown = tab.rows.iter().filter_map(|row| match row {
        Row::Line { line, .. } => Some(line.id.at),
        Row::Marker { .. } => None,
    });
    let first = shown.clone().next().into_iter();
    let last = shown.next_back();
    let mut days = span
        .into_iter()
        .flat_map(|(from, to)| [from, (to - 1).max(from)])
        .chain(first)
        .chain(last)
        .map(day);
    let one = days.next();
    days.any(|other| Some(other) != one)
}

fn empty_message(tab: &Tab) -> String {
    if !tab.ready {
        return "Reading…".into();
    }
    let failed = tab.status.values().find_map(|status| match status {
        Status::Failed(problem) => Some(problem.to_string()),
        _ => None,
    });
    if let Some(failed) = failed {
        return failed;
    }
    let filtered = tab.around.is_some()
        || !tab.search.text.is_empty() && tab.search.only_matches
        || !tab.hidden_levels.is_empty()
        || !tab.hidden_files.is_empty()
        || !tab.range_label.is_empty();
    if filtered {
        "No lines match the filters. Click × on a filter below, or press Esc to clear a search."
            .into()
    } else {
        "Nothing here yet. New lines show up as they’re written.".into()
    }
}

pub fn list(frame: &mut Frame, app: &mut App, area: Rect) -> Option<(Millis, Millis)> {
    let focused = app.panel_focused(Focus::Logs);
    let mut block = Block::bordered()
        .border_style(border(focused))
        .title(Span::styled(" Logs ", bold()));
    if area.width >= 60 {
        let tip = match app.keys.hint(Action::Menu) {
            key if key.is_empty() => " right-click a line for actions ".into(),
            key => format!(" right-click or {key} for actions "),
        };
        let tip = Shown::styled(tip, dim()).right_aligned();
        block = block.title(tip);
    }
    let inside = block.inner(area);
    frame.render_widget(block, area);
    app.hits.add(area, Spot::LogPanel);
    let height = usize::from(inside.height);
    app.height = height;
    let names = app.tabs.get(app.current).map(|tab| file_names(app, tab))?;
    let over = match app.hover {
        Some(Spot::Row(row)) => Some(row),
        _ => None,
    };
    let tab = app.tabs.get_mut(app.current)?;
    if tab.rows.is_empty() || tab.length == 0 {
        let message = empty_message(tab);
        let lines = wrapped(
            vec![Span::styled(message, dim())],
            inside.width.saturating_sub(4).into(),
        );
        let top = inside.y + inside.height / 3;
        let spot = Rect::new(
            inside.x + 2,
            top,
            inside.width.saturating_sub(4),
            inside.bottom().saturating_sub(top),
        );
        let lines: Vec<Shown> = lines.into_iter().map(Shown::from).collect();
        frame.render_widget(Paragraph::new(lines), spot);
        return None;
    }
    let file_width = if names.len() > 1 && app.columns.shows(Column::File) {
        let longest = names.values().map(|name| name.width()).max().unwrap_or(0);
        longest.min((usize::from(inside.width) / 5).clamp(6, 24))
    } else {
        0
    };
    let mut look = Look {
        clock: app.clock,
        levels: LevelSet::default(),
        dated: several_days(app.clock, tab),
        files: names,
        file_width,
        pattern: tab.highlight.as_ref(),
        columns: app.columns,
        wrap: app.wrap,
        shift: app.shift,
        width: inside.width.into(),
    };
    let count = tab.rows.len();
    let cursor = tab.cursor.saturating_sub(tab.start).min(count - 1);
    if mem::take(&mut app.line_end) && !app.wrap {
        const WIDE: usize = 100_000;
        (look.shift, look.width) = (0, WIDE);
        let longest = look.row(&tab.rows[cursor]).first().map_or(0, |spans| {
            spans.iter().map(|span| span.content.width()).sum()
        });
        app.shift = longest.saturating_sub(inside.width.into());
        (look.shift, look.width) = (app.shift, inside.width.into());
    }
    let mut made: HashMap<usize, Vec<Vec<Span<'static>>>> = HashMap::new();
    let tall = |index: usize, made: &mut HashMap<usize, Vec<Vec<Span<'static>>>>| {
        made.entry(index)
            .or_insert_with(|| look.row(&tab.rows[index]))
            .len()
    };
    let first_from = |last: usize, room: usize, made: &mut _| {
        let mut used = 0;
        let mut first = last;
        for index in (0..=last).rev() {
            used += tall(index, made);
            if used > room {
                break;
            }
            first = index;
        }
        first
    };
    let top = tab.top.saturating_sub(tab.start).min(count - 1);
    let last = first_from(count - 1, height, &mut made);
    let lowest = first_from(cursor, height, &mut made);
    let top = if tab.center {
        first_from(cursor, height / 2 + 1, &mut made)
    } else if tab.follow {
        last
    } else {
        top
    };
    let top = top.clamp(lowest, cursor).min(last.max(lowest));
    tab.center = false;
    tab.top = tab.start + top;
    let range = tab.anchor.and_then(|_| tab.selected());
    let chosen = if focused { selected() } else { resting() };
    let mut screen = Vec::new();
    let mut seen: Option<(Millis, Millis)> = None;
    let mut rows_shown = 0;
    let mut at_end = false;
    for index in top..count {
        if screen.len() >= height {
            break;
        }
        let row = &tab.rows[index];
        let lines = made.remove(&index).unwrap_or_else(|| look.row(row));
        let at_cursor = index == cursor;
        let mut picked = at_cursor;
        if let Row::Line { line, .. } = row {
            picked |= range.is_some_and(|(from, to)| (from..=to).contains(&line.id));
            let at = line.id.at;
            seen = Some(seen.map_or((at, at), |(from, to)| (from.min(at), to.max(at))));
        }
        rows_shown += 1;
        at_end = tab.start + index + 1 >= tab.length;
        let pointed = over == Some(tab.start + index);
        for spans in lines {
            if screen.len() >= height {
                at_end = false;
                break;
            }
            let y = inside.y + screen.len() as u16;
            app.hits.add(
                Rect::new(inside.x, y, inside.width, 1),
                Spot::Row(tab.start + index),
            );
            screen.push(if picked {
                marked(spans, look.width, chosen, at_cursor && range.is_some())
            } else if pointed {
                underlined(spans, look.width)
            } else {
                Shown::from(spans)
            });
        }
    }
    frame.render_widget(Paragraph::new(screen), inside);
    if tab.length > rows_shown && inside.height > 0 {
        let positions = tab.length - rows_shown + 1;
        let position = if at_end {
            positions - 1
        } else {
            tab.top.min(positions.saturating_sub(2))
        };
        let mut state = ScrollbarState::new(positions)
            .position(position)
            .viewport_content_length(rows_shown);
        let bar = Rect::new(area.right() - 1, inside.y, 1, inside.height);
        app.hits.add(bar, Spot::Scrollbar);
        let thumb = if app.hover == Some(Spot::Scrollbar) || app.drag.is_some() {
            accent()
        } else {
            Style::new()
        };
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .track_style(border(focused))
                .thumb_style(thumb),
            bar,
            &mut state,
        );
    }
    seen
}

fn underlined(spans: Vec<Span<'static>>, width: usize) -> Shown<'static> {
    let used: usize = spans.iter().map(|span| span.content.width()).sum();
    let mut spans: Vec<Span> = spans
        .into_iter()
        .map(|span| Span::styled(span.content, span.style.patch(hovered())))
        .collect();
    spans.push(Span::styled(
        " ".repeat(width.saturating_sub(used)),
        hovered(),
    ));
    Shown::from(spans)
}

pub fn marked(
    spans: Vec<Span<'static>>,
    width: usize,
    chosen: Style,
    head_of_selection: bool,
) -> Shown<'static> {
    let mut used = 0;
    let base = if head_of_selection {
        chosen.add_modifier(Modifier::BOLD)
    } else {
        chosen
    };
    let mut spans: Vec<Span> = spans
        .into_iter()
        .map(|span| {
            used += span.content.width();
            let style = if span.style == matched() {
                span.style
            } else {
                base
            };
            Span::styled(span.content, style)
        })
        .collect();
    spans.push(Span::styled(" ".repeat(width.saturating_sub(used)), base));
    Shown::from(spans)
}
