use pulse_core::Millis;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line as Shown, Span},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::{App, Drag, Scale},
    input::hit::Spot,
    input::ring::Zone,
    ui::text::{compact, counted},
    ui::theme::{accent, bad, dim, held},
};

const BARS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

fn columns(app: &App, width: usize, bins: usize) -> Vec<(u64, u64)> {
    let mut columns = vec![(0u64, 0u64); width];
    let Some(tab) = app.tab() else {
        return columns;
    };
    for file in tab.overview.sources.iter().flat_map(|source| &source.files) {
        for (column, held) in columns.iter_mut().enumerate() {
            let low = column * bins / width;
            let high = ((column + 1) * bins / width).max(low + 1);
            for bin in file.bins.iter().take(high).skip(low) {
                held.0 += u64::from(bin.total);
                held.1 += u64::from(bin.errors);
            }
        }
    }
    columns
}

pub fn timeline(frame: &mut Frame, app: &mut App, area: Rect, seen: Option<(Millis, Millis)>) {
    let Some(tab) = app.tab() else {
        return;
    };
    let Some((start, end)) = tab.overview.span else {
        return;
    };
    let bins = tab
        .overview
        .sources
        .iter()
        .flat_map(|source| &source.files)
        .map(|file| file.bins.len())
        .max()
        .unwrap_or(0);
    if bins == 0 || end - start <= 1000 || area.width < 20 || area.height == 0 {
        return;
    }
    let range = tab.range;
    let range_label = tab.range_label.clone();
    let clock = app.clock;
    let scale = Scale {
        x: area.x + 1,
        width: area.width - 2,
        start,
        end,
    };
    app.scale = Some(scale);
    app.hits.add(area, Spot::Timeline);
    let width = usize::from(scale.width);
    let rows = if area.height >= 3 {
        usize::from(area.height) - 1
    } else {
        usize::from(area.height)
    };
    let columns = columns(app, width, bins);
    let most = columns
        .iter()
        .map(|column| column.0)
        .max()
        .unwrap_or(0)
        .max(1);
    let keyed = app.held(Zone::Chart).is_some();
    let at = app.chart_at.min(width.saturating_sub(1));
    let drag = match app.drag {
        Some(Drag::Time { from, to }) if from != to => {
            Some((scale.column(from.min(to)), scale.column(from.max(to))))
        }
        _ if keyed => app.chart_from.map(|from| (from.min(at), from.max(at))),
        _ => None,
    };
    let pointed = if keyed {
        Some(at)
    } else {
        (app.hover == Some(Spot::Timeline)).then(|| scale.column(app.pointer.0))
    };
    let step = scale.step();
    for row in 0..rows {
        let below = 8 * (rows - 1 - row) as u64;
        let mut spans = Vec::with_capacity(width);
        for (column, &(total, errors)) in columns.iter().enumerate() {
            let eighths = if total == 0 {
                0
            } else {
                (total * 8 * rows as u64 / most).max(1)
            };
            let level = eighths.saturating_sub(below).min(8) as usize;
            let low = start + (column as f64 * step) as Millis;
            let high = start + ((column + 1) as f64 * step) as Millis;
            let inside = range.contains(low) || range.contains((high - 1).max(low));
            let mut style = match (inside, errors > 0) {
                (false, _) => dim(),
                (true, true) => bad(),
                (true, false) => accent(),
            };
            if seen.is_some_and(|(first, last)| low <= last && high > first) {
                style = style.bg(Color::DarkGray);
            }
            if drag.is_some_and(|(from, to)| (from..=to).contains(&column)) {
                style = style.bg(Color::Blue);
            }
            let mut glyph = BARS[level];
            if pointed == Some(column) {
                if level == 0 {
                    glyph = "│";
                    style = style.remove_modifier(Modifier::DIM);
                } else {
                    style = style.add_modifier(Modifier::REVERSED);
                }
            }
            spans.push(Span::styled(glyph, style));
        }
        let line = Rect::new(scale.x, area.y + row as u16, scale.width, 1);
        frame.render_widget(Shown::from(spans), line);
    }
    if rows == usize::from(area.height) {
        return;
    }
    let dated = clock.day_number(start) != clock.day_number((end - 1).max(start));
    let name = |at: Millis| {
        if dated {
            clock
                .date_time(at)
                .get(5..19)
                .unwrap_or_default()
                .to_string()
        } else {
            clock.time(at)
        }
    };
    let below = Rect::new(scale.x, area.y + rows as u16, scale.width, 1);
    let (first, last) = (name(start), name((end - 1).max(start)));
    let strong = if keyed {
        held()
    } else {
        Style::new().add_modifier(Modifier::BOLD)
    };
    let (info, style) = if let Some((from, to)) = drag {
        let from = scale.at(scale.x + from as u16);
        let to = scale.until(scale.x + to as u16);
        let how = if keyed { "Enter" } else { "release" };
        (
            format!("{} to {}, {how} to show only this", name(from), name(to)),
            strong,
        )
    } else if let Some(column) = pointed {
        let (total, errors) = columns[column];
        let at = name(scale.at(scale.x + column as u16));
        let mut info = format!("{at}: {}", counted(total as usize, "line"));
        if errors > 0 {
            info.push_str(&format!(", {} errors", compact(errors as usize)));
        }
        let (info, style) = if keyed {
            (format!("◂ {info}. Enter goes there, v selects ▸"), held())
        } else {
            (
                format!("{info}. Click to go there, drag to select."),
                Style::new(),
            )
        };
        (info, style)
    } else if !range_label.is_empty() {
        (
            format!("showing {range_label}"),
            Style::new().fg(Color::Cyan),
        )
    } else {
        ("click to jump, drag to select a time range".into(), dim())
    };
    frame.render_widget(Shown::styled(first.clone(), dim()), below);
    frame.render_widget(Shown::styled(last.clone(), dim()).right_aligned(), below);
    let room = usize::from(below.width).saturating_sub(first.width() + last.width() + 4);
    if info.width() <= room {
        let middle = Rect::new(below.x + first.width() as u16 + 2, below.y, room as u16, 1);
        frame.render_widget(Shown::styled(info, style).centered(), middle);
    }
}
