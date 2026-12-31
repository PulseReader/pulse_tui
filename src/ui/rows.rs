use std::collections::HashMap;

use pulse_core::{Clock, FileId, LevelSet, Line, Row, Severity, about_message};
use ratatui::{
    style::{Color, Style},
    text::Span,
};
use regex::Regex;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{
    app::time,
    ui::text::{clean, counted},
    ui::theme::{dim, level_style, matched},
};

const TALLEST: usize = 20;
const CONTINUED: usize = 8;

pub fn fit_short(text: &str, width: usize) -> String {
    let text = clean(text);
    if text.width() <= width {
        text.into_owned()
    } else {
        fit(&text, width)
    }
}

pub fn fit(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    let long = text.width() > width;
    for c in text.chars() {
        let wide = c.width().unwrap_or(0);
        if used + wide > width.saturating_sub(usize::from(long)) {
            break;
        }
        out.push(c);
        used += wide;
    }
    if long && width > 0 {
        out.push('…');
        used += 1;
    }
    out.extend(std::iter::repeat_n(' ', width.saturating_sub(used)));
    out
}

pub fn fit_name(name: &str, width: usize) -> String {
    if name.width() > width && name.contains('/') && width > 0 {
        fit(&format!("…{}", tail(name, width - 1)), width)
    } else {
        fit(name, width)
    }
}

pub fn tail(text: &str, width: usize) -> &str {
    let mut used = 0;
    let mut from = text.len();
    for (at, c) in text.char_indices().rev() {
        used += c.width().unwrap_or(0);
        if used > width {
            break;
        }
        from = at;
    }
    &text[from..]
}

fn head(text: &str, bytes: usize) -> &str {
    &text[..text.floor_char_boundary(bytes)]
}

pub fn wrapped(spans: Vec<Span<'static>>, room: usize) -> Vec<Vec<Span<'static>>> {
    let mut lines = vec![Vec::new()];
    let mut used = 0;
    for span in spans {
        let mut piece = String::new();
        for c in span.content.chars() {
            let wide = c.width().unwrap_or(0);
            if used + wide > room && used > 0 {
                if !piece.is_empty() {
                    let done = Span::styled(std::mem::take(&mut piece), span.style);
                    if let Some(line) = lines.last_mut() {
                        line.push(done);
                    }
                }
                lines.push(Vec::new());
                used = 0;
            }
            piece.push(c);
            used += wide;
        }
        if !piece.is_empty() {
            let done = Span::styled(piece, span.style);
            if let Some(line) = lines.last_mut() {
                line.push(done);
            }
        }
    }
    lines
}

pub fn cut(spans: Vec<Span<'static>>, skip: usize, room: usize) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut column = 0;
    for span in spans {
        let mut piece = String::new();
        for c in span.content.chars() {
            let wide = c.width().unwrap_or(0);
            if column >= skip && column + wide <= skip + room {
                piece.push(c);
            }
            column += wide;
            if column >= skip + room {
                break;
            }
        }
        if !piece.is_empty() {
            out.push(Span::styled(piece, span.style));
        }
        if column >= skip + room {
            break;
        }
    }
    out
}

pub fn highlighted(text: &str, pattern: Option<&Regex>) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut at = 0;
    if let Some(pattern) = pattern {
        for found in pattern.find_iter(text).take(100) {
            if found.is_empty() {
                continue;
            }
            if found.start() > at {
                spans.push(Span::raw(text[at..found.start()].to_string()));
            }
            spans.push(Span::styled(found.as_str().to_string(), matched()));
            at = found.end();
        }
    }
    if at < text.len() {
        spans.push(Span::raw(text[at..].to_string()));
    }
    spans
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Time,
    Level,
    File,
    Fields,
}

impl Column {
    pub const ALL: [Self; 4] = [Self::Time, Self::Level, Self::File, Self::Fields];

    pub fn name(self) -> &'static str {
        match self {
            Self::Time => "Time",
            Self::Level => "Level",
            Self::File => "File",
            Self::Fields => "Fields",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Columns {
    hidden: [bool; 4],
}

impl Columns {
    pub fn shows(self, column: Column) -> bool {
        !self.hidden[column as usize]
    }

    pub fn set(&mut self, column: Column, shown: bool) {
        self.hidden[column as usize] = !shown;
    }

    pub fn toggle(&mut self, column: Column) {
        self.set(column, !self.shows(column));
    }

    pub fn hidden(self) -> usize {
        self.hidden.iter().filter(|hidden| **hidden).count()
    }
}

pub struct Look<'a> {
    pub clock: Clock,
    pub levels: LevelSet,
    pub dated: bool,
    pub files: HashMap<FileId, String>,
    pub file_width: usize,
    pub pattern: Option<&'a Regex>,
    pub columns: Columns,
    pub wrap: bool,
    pub shift: usize,
    pub width: usize,
}

impl Look<'_> {
    fn level(&self, severity: Option<&Severity>) -> (String, Style) {
        let found = severity.and_then(|severity| self.levels.resolve(severity));
        match (found, severity) {
            (Some(level), _) => (level.name.clone(), level_style(level.severity)),
            (None, Some(Severity::Name(name))) => (clean(name).into_owned(), Style::new()),
            _ => (String::new(), Style::new()),
        }
    }

    fn message(&self, line: &Line, hit: bool, room: usize) -> Vec<Vec<Span<'static>>> {
        let pattern = self.pattern.filter(|_| hit);
        let limit = if self.wrap {
            room * CONTINUED
        } else {
            self.shift + room
        };
        let shape = |spans| {
            if self.wrap {
                wrapped(spans, room)
            } else {
                vec![cut(spans, self.shift, room)]
            }
        };
        let text = |part: &str| {
            let part = part.strip_suffix('\r').unwrap_or(part);
            clean(head(part, limit * 4 + 256)).into_owned()
        };
        let mut parts = line.message.split('\n');
        let mut first = highlighted(&text(parts.next().unwrap_or_default()), pattern);
        if self.columns.shows(Column::Fields) {
            let mut used: usize = first.iter().map(|span| span.content.width()).sum();
            for (name, value) in &line.fields {
                if used > limit {
                    break;
                }
                if about_message(name) {
                    continue;
                }
                let name = format!("  {}=", clean(name));
                let value = clean(head(value, limit * 4)).into_owned();
                used += name.width() + value.width();
                first.push(Span::styled(name, dim()));
                first.push(Span::styled(value, Style::new().fg(Color::Cyan)));
            }
        }
        let mut rows = shape(first);
        for part in parts.by_ref().take(CONTINUED) {
            rows.extend(shape(highlighted(&text(part), pattern)));
        }
        let mut more = parts.count();
        if rows.len() > TALLEST {
            more += rows.len() - TALLEST;
            rows.truncate(TALLEST);
        }
        if more > 0 {
            let note = format!("… {} more, Enter shows everything", counted(more, "line"));
            rows.push(vec![Span::styled(fit(&note, room), dim())]);
        }
        rows
    }

    pub fn row(&self, row: &Row) -> Vec<Vec<Span<'static>>> {
        let line = match row {
            Row::Marker { text, .. } => {
                let note = format!("── {} ──", clean(text));
                return vec![vec![Span::styled(fit(&note, self.width), dim())]];
            }
            Row::Line { line, .. } => line,
        };
        let hit = matches!(row, Row::Line { hit: true, .. });
        let (level, style) = self.level(line.severity.as_ref());
        let mut front = Vec::new();
        if self.columns.shows(Column::Time) {
            let stamp = time::stamp(self.clock, line.id.at, self.dated);
            front.extend([Span::styled(stamp, dim()), Span::raw(" ")]);
        }
        if self.columns.shows(Column::Level) {
            front.extend([Span::styled(fit(&level, 5), style), Span::raw(" ")]);
        }
        if self.file_width > 0 {
            let name = self
                .files
                .get(&line.id.file_id())
                .map_or("", String::as_str);
            let name = fit_name(name, self.file_width);
            front.push(Span::styled(name, Style::new().fg(Color::Cyan)));
            front.push(Span::raw(" "));
        }
        let indent: usize = front.iter().map(|span| span.content.width()).sum();
        let room = self.width.saturating_sub(indent).max(10);
        let mut rows = self.message(line, hit, room).into_iter();
        front.extend(rows.next().unwrap_or_default());
        let mut lines = vec![front];
        lines.extend(rows.map(|mut row| {
            row.insert(0, Span::raw(" ".repeat(indent)));
            row
        }));
        lines
    }
}

pub fn folded(text: &str, room: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.width() + 1 + word.width() > room {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for c in word.chars() {
            if !line.is_empty() && line.width() + c.width().unwrap_or(0) > room {
                lines.push(std::mem::take(&mut line));
            }
            line.push(c);
        }
    }
    lines.push(line);
    lines
}
