use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use pulse_core::{
    Counts, FileId, Filter, LineId, Load, MINUTE, MatchCount, Millis, Op, Overview, ProjectId, Row,
    Selection, SessionId, SourceId, Status, about_message, parse_query, phrase,
};
use pulse_engine::{Command, Goto};
use regex::{Regex, RegexBuilder};

use crate::app::open::Found;

pub const EDGE: usize = 200;

pub struct Link(pub async_channel::Sender<Command>);

impl Link {
    pub fn send(&self, command: Command) {
        let _ = self.0.try_send(command);
    }
}

pub const MARGINS: [(Millis, &str); 9] = [
    (MINUTE, "1 minute"),
    (5 * MINUTE, "5 minutes"),
    (15 * MINUTE, "15 minutes"),
    (30 * MINUTE, "30 minutes"),
    (60 * MINUTE, "1 hour"),
    (180 * MINUTE, "3 hours"),
    (360 * MINUTE, "6 hours"),
    (720 * MINUTE, "12 hours"),
    (1440 * MINUTE, "24 hours"),
];

#[derive(Clone, Copy, Debug)]
pub struct Around {
    pub at: Millis,
    pub step: usize,
    pub followed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Search {
    pub text: String,
    pub regex: bool,
    pub match_case: bool,
    pub only_matches: bool,
    pub newer: bool,
}

pub struct Tab {
    pub title: String,
    pub project: ProjectId,
    pub request: u64,
    pub session: Option<SessionId>,
    pub sources: Vec<(Found, Load)>,
    pub rows: Vec<Row>,
    pub start: usize,
    pub length: usize,
    pub before: usize,
    pub total: usize,
    pub counts: Counts,
    pub number: u64,
    pub drawn: u64,
    pub cursor: usize,
    pub cursor_line: Option<LineId>,
    pub top: usize,
    pub follow: bool,
    pub anchor: Option<LineId>,
    pub requested: Option<usize>,
    pub chased: Option<LineId>,
    pub jump: Option<LineId>,
    pub seek_at: Option<Millis>,
    pub seeking: bool,
    pub seek_match: bool,
    pub origin: Option<Option<LineId>>,
    pub hops: usize,
    pub hop_from: Option<LineId>,
    pub hop_newer: bool,
    pub center: bool,
    pub search: Search,
    pub highlight: Option<Regex>,
    pub hidden_levels: HashSet<String>,
    pub hidden_files: HashSet<FileId>,
    pub range: Selection,
    pub range_label: String,
    pub around: Option<Around>,
    pub overview: Arc<Overview>,
    pub status: HashMap<SourceId, Status>,
    pub fields: HashSet<Arc<str>>,
    pub ready: bool,
    pub loading_earlier: bool,
    pub left_at: i64,
}

pub fn everything() -> Selection {
    Selection::everything(i64::MIN)
}

impl Tab {
    pub fn new(
        title: String,
        project: ProjectId,
        request: u64,
        sources: Vec<(Found, Load)>,
    ) -> Self {
        Self {
            title,
            project,
            request,
            session: None,
            sources,
            rows: Vec::new(),
            start: 0,
            length: 0,
            before: 0,
            total: 0,
            counts: Counts::default(),
            number: 0,
            drawn: 0,
            cursor: 0,
            cursor_line: None,
            top: 0,
            follow: true,
            anchor: None,
            requested: None,
            chased: None,
            jump: None,
            seek_at: None,
            seeking: false,
            seek_match: false,
            origin: None,
            hops: 0,
            hop_from: None,
            hop_newer: false,
            center: false,
            search: Search::default(),
            highlight: None,
            hidden_levels: HashSet::new(),
            hidden_files: HashSet::new(),
            range: everything(),
            range_label: String::new(),
            around: None,
            overview: Arc::default(),
            status: HashMap::new(),
            fields: HashSet::new(),
            ready: false,
            loading_earlier: false,
            left_at: 0,
        }
    }

    pub fn end(&self) -> usize {
        self.start + self.rows.len()
    }

    pub fn row(&self, at: usize) -> Option<&Row> {
        self.rows.get(at.checked_sub(self.start)?)
    }

    pub fn find(&self, line: LineId) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| matches!(row, Row::Line { line: held, .. } if held.id == line))
            .map(|at| self.start + at)
    }

    pub fn line_at(&self, at: usize) -> Option<LineId> {
        let within = at.checked_sub(self.start)?;
        let held = self.rows.get(..=within)?;
        held.iter().rev().find_map(|row| match row {
            Row::Line { line, .. } => Some(line.id),
            Row::Marker { .. } => None,
        })
    }

    pub fn filter(&self) -> Filter {
        if let Some(around) = self.around {
            return Filter {
                text: String::new(),
                match_case: false,
                regex: false,
                only_matches: false,
                only_unfit: false,
                range: Selection::around(around.at, MARGINS[around.step].0),
                hidden_files: HashSet::new(),
                hidden_levels: HashSet::new(),
            };
        }
        Filter {
            text: self.search.text.clone(),
            match_case: self.search.match_case,
            regex: self.search.regex,
            only_matches: self.search.only_matches,
            only_unfit: false,
            range: self.range,
            hidden_files: self.hidden_files.clone(),
            hidden_levels: self.hidden_levels.clone(),
        }
    }

    pub fn highlighter(&self) -> Option<Regex> {
        if self.around.is_some() || self.search.text.is_empty() {
            return None;
        }
        let query = parse_query(&self.search.text, |name| {
            name == "level" || about_message(name) || self.fields.contains(name)
        });
        let needle = if self.search.regex {
            query.text
        } else if query.text.is_empty() {
            let term = query
                .terms
                .into_iter()
                .find(|term| term.op == Op::Is && about_message(&term.field));
            term.map(|term| term.value).unwrap_or_default()
        } else {
            phrase(&query.text).into_owned()
        };
        if needle.is_empty() {
            return None;
        }
        let pattern = if self.search.regex {
            needle
        } else {
            regex::escape(&needle)
        };
        RegexBuilder::new(&pattern)
            .case_insensitive(!self.search.match_case)
            .build()
            .ok()
    }

    pub fn take_rows(
        &mut self,
        trimmed: usize,
        from: usize,
        rows: Vec<Row>,
        start: usize,
        length: usize,
    ) -> Option<LineId> {
        let offset = self.cursor.saturating_sub(self.top);
        self.learn(&rows);
        let trimmed = trimmed.min(self.rows.len());
        self.rows.drain(..trimmed);
        let from = from.min(self.rows.len());
        self.rows.truncate(from);
        self.rows.extend(rows);
        self.start = start;
        self.length = length;
        self.settle(offset)
    }

    pub fn take_earlier(
        &mut self,
        trimmed: usize,
        rows: Vec<Row>,
        start: usize,
        length: usize,
    ) -> Option<LineId> {
        let offset = self.cursor.saturating_sub(self.top);
        self.learn(&rows);
        let keep = self.rows.len().saturating_sub(trimmed);
        self.rows.truncate(keep);
        self.rows.splice(0..0, rows);
        self.start = start;
        self.length = length;
        self.settle(offset)
    }

    fn learn(&mut self, rows: &[Row]) {
        for row in rows {
            if let Row::Line { line, .. } = row {
                for (name, _) in &line.fields {
                    if !self.fields.contains(name) {
                        self.fields.insert(name.clone());
                    }
                }
            }
        }
    }

    fn settle(&mut self, offset: usize) -> Option<LineId> {
        if self.length == 0 {
            (self.cursor, self.top, self.requested) = (0, 0, None);
            return None;
        }
        if let Some(row) = self.requested
            && self.row(row.min(self.length - 1)).is_some()
        {
            self.requested = None;
        }
        if self.follow {
            self.cursor = self.length - 1;
            self.cursor_line = self.line_at(self.cursor);
            return None;
        }
        if let Some(at) = self.seek_at {
            if !self.arrive(at) {
                let last = self.end().saturating_sub(1).max(self.start);
                self.cursor = self.cursor.clamp(self.start, last);
                self.top = self.cursor.saturating_sub(offset);
            }
            return None;
        }
        if let Some(jump) = self.jump
            && let Some(at) = self.find(jump)
        {
            self.jump = None;
            self.cursor = at;
            self.cursor_line = Some(jump);
            self.center = true;
            return None;
        }
        if let Some(line) = self.cursor_line {
            if let Some(at) = self.find(line) {
                self.cursor = at;
                self.top = at.saturating_sub(offset);
                return None;
            }
            let after = self
                .rows
                .iter()
                .position(|row| matches!(row, Row::Line { line: held, .. } if held.id >= line));
            let covered = match after {
                Some(0) => self.start == 0,
                Some(_) => true,
                None => self.end() >= self.length,
            };
            if !covered && !self.seeking && self.chased != Some(line) {
                self.chased = Some(line);
                return Some(line);
            }
            if let Some(after) = after {
                self.cursor = self.start + after;
                self.cursor_line = self.line_at(self.cursor);
                self.top = self.cursor.saturating_sub(offset);
                return None;
            }
        }
        self.cursor = self.cursor.min(self.length - 1);
        if self.requested.is_none() {
            let last = self.end().saturating_sub(1).max(self.start);
            self.cursor = self.cursor.clamp(self.start, last);
        }
        self.cursor_line = self.line_at(self.cursor);
        self.top = self.cursor.saturating_sub(offset);
        None
    }

    pub fn scroll(&self, link: &Link, to: Goto) {
        if let Some(session) = self.session {
            link.send(Command::Scroll {
                session,
                view: self.drawn,
                to,
            });
        }
    }

    fn first_from(&self, at: Millis) -> Option<usize> {
        let found = self
            .rows
            .iter()
            .position(|row| matches!(row, Row::Line { line, .. } if line.id.at >= at));
        match found {
            Some(0) if self.start > 0 => None,
            Some(index) => Some(self.start + index),
            None if self.end() >= self.length => self.length.checked_sub(1),
            None => None,
        }
    }

    fn arrive(&mut self, at: Millis) -> bool {
        let Some(row) = self.first_from(at) else {
            return false;
        };
        self.seek_at = None;
        self.cursor = row;
        self.cursor_line = self.line_at(row);
        self.center = true;
        true
    }

    pub fn go_to_time(&mut self, link: &Link, at: Millis) {
        (self.jump, self.chased, self.seeking, self.requested) = (None, None, false, None);
        self.anchor = None;
        self.follow = false;
        self.seek_at = Some(at);
        self.scroll(
            link,
            Goto::Line(LineId {
                at,
                source: SourceId(0),
                file: 0,
                offset: 0,
            }),
        );
        if !self.arrive(at)
            && self.start > 0
            && matches!(self.rows.first(), Some(Row::Line { line, .. }) if line.id.at >= at)
        {
            self.requested = Some(self.start - 1);
            self.scroll(link, Goto::Row(self.start - 1));
        }
    }

    pub fn pin(&self, link: &Link) {
        if !self.follow
            && self.seek_at.is_none()
            && self.end() >= self.length
            && let Some(line) = self.cursor_line
        {
            self.scroll(link, Goto::Line(line));
        }
    }

    pub fn refilter(&mut self, link: &Link) {
        self.highlight = self.highlighter();
        (self.anchor, self.jump, self.chased, self.seeking) = (None, None, None, false);
        self.hops = 0;
        self.seek_at = None;
        let Some(session) = self.session else {
            return;
        };
        if !self.follow
            && let Some(line) = self.cursor_line
        {
            self.scroll(link, Goto::Line(line));
        }
        self.number += 1;
        link.send(Command::Show {
            session,
            view: self.number,
            filter: self.filter(),
        });
    }

    pub fn follow_on(&mut self, link: &Link) {
        self.follow = true;
        self.hops = 0;
        (self.jump, self.seek_at, self.seeking, self.requested) = (None, None, false, None);
        if self.length > 0 {
            self.cursor = self.length - 1;
            self.cursor_line = self.line_at(self.cursor);
        }
        self.scroll(link, Goto::Latest);
    }

    fn follow_off(&mut self, link: &Link) {
        if self.follow {
            self.follow = false;
            if let Some(line) = self.cursor_line {
                self.scroll(link, Goto::Line(line));
            }
        }
    }

    pub fn move_to(&mut self, link: &Link, target: usize) {
        if self.length == 0 {
            return;
        }
        let target = target.min(self.length - 1);
        (self.jump, self.seek_at, self.seeking, self.chased) = (None, None, false, None);
        self.hops = 0;
        if target + 1 == self.length && target >= self.cursor && self.around.is_none() {
            if !self.follow {
                self.follow_on(link);
            }
            return;
        }
        if target == self.cursor {
            return;
        }
        self.follow_off(link);
        self.cursor = target;
        self.cursor_line = self.line_at(target);
        self.prefetch(link);
    }

    pub fn prefetch(&mut self, link: &Link) {
        let at = self.cursor;
        let outside = self.row(at).is_none();
        let low = self.start > 0 && at < self.start + EDGE;
        let high = self.end() < self.length && at + EDGE >= self.end();
        let asked = self
            .requested
            .is_some_and(|row| row.abs_diff(at) < 2 * EDGE);
        if (outside || low || high) && !asked {
            self.requested = Some(at);
            self.scroll(link, Goto::Row(at));
        }
    }

    pub fn step_match(&mut self, link: &Link, newer: bool) -> bool {
        let from = if self.follow { None } else { self.cursor_line };
        self.step_from(link, from, newer)
    }

    pub fn step_from(&mut self, link: &Link, from: Option<LineId>, newer: bool) -> bool {
        let found = matches!(self.counts.matches, MatchCount::Found(count) if count > 0);
        let Some(session) = self.session.filter(|_| found) else {
            return false;
        };
        self.follow = false;
        self.seeking = true;
        (self.hops, self.hop_from, self.hop_newer) = (0, from, newer);
        link.send(Command::FindHit {
            session,
            view: self.drawn,
            from,
            forward: newer,
        });
        true
    }

    pub fn go_back(&mut self, link: &Link, origin: Option<LineId>) {
        let Some(line) = origin else {
            return self.follow_on(link);
        };
        self.follow = false;
        match self.find(line) {
            Some(at) => (self.cursor, self.cursor_line, self.center) = (at, Some(line), true),
            None => self.jump = Some(line),
        }
        self.scroll(link, Goto::Line(line));
    }

    fn wrapped_round(&self, line: LineId) -> Option<&'static str> {
        let newer = match self.hop_from {
            None => self.hop_newer,
            Some(from) if self.hop_newer => line <= from,
            Some(from) => line >= from,
        };
        newer.then_some(if self.hop_newer {
            "Search passed the newest line and went on from the oldest."
        } else {
            "Search passed the oldest line and went on from the newest."
        })
    }

    pub fn hit(&mut self, link: &Link, line: LineId) -> Option<&'static str> {
        let note = self.wrapped_round(line);
        if self.hops > 0
            && let Some(session) = self.session
        {
            self.hops -= 1;
            self.hop_from = Some(line);
            link.send(Command::FindHit {
                session,
                view: self.drawn,
                from: Some(line),
                forward: self.hop_newer,
            });
            return note;
        }
        (self.seeking, self.follow) = (false, false);
        self.seek_at = None;
        match self.find(line) {
            Some(at) => {
                (self.cursor, self.cursor_line, self.jump) = (at, Some(line), None);
                self.center = true;
                self.prefetch(link);
            }
            None => self.jump = Some(line),
        }
        note
    }

    pub fn scroll_view(&mut self, link: &Link, delta: isize, visible: usize) {
        if self.length == 0 || (self.follow && delta > 0) {
            return;
        }
        let top = self
            .top
            .saturating_add_signed(delta)
            .min(self.length.saturating_sub(1));
        self.follow_off(link);
        self.top = top;
        let bottom = top + visible.saturating_sub(1);
        if self.cursor < top {
            self.move_to(link, top);
        } else if self.cursor > bottom {
            self.move_to(link, bottom);
        }
    }

    pub fn selected(&self) -> Option<(LineId, LineId)> {
        let cursor = self.cursor_line?;
        let anchor = self.anchor.unwrap_or(cursor);
        Some((anchor.min(cursor), anchor.max(cursor)))
    }
}

#[cfg(test)]
mod tests {
    use pulse_core::{Line, LineFields, SourceId};

    use super::*;

    fn id(n: i64) -> LineId {
        LineId {
            at: n,
            source: SourceId(1),
            file: 0,
            offset: n as u64,
        }
    }

    fn row(n: i64) -> Row {
        Row::Line {
            line: Arc::new(Line {
                id: id(n),
                severity: None,
                message: format!("line {n}").into(),
                fields: LineFields::default(),
                raw: format!("line {n}").into(),
                fits: true,
            }),
            hit: false,
        }
    }

    fn rows(range: std::ops::Range<i64>) -> Vec<Row> {
        range.map(row).collect()
    }

    fn tab() -> Tab {
        Tab::new("t".into(), ProjectId(1), 1, Vec::new())
    }

    fn sent(commands: &async_channel::Receiver<Command>) -> Vec<String> {
        std::iter::from_fn(|| commands.try_recv().ok())
            .map(|command| match command {
                Command::Scroll { to, .. } => match to {
                    Goto::Row(row) => format!("row {row}"),
                    Goto::Latest => "latest".into(),
                    Goto::Line(line) => format!("line {}", line.at),
                },
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn moving_up_stops_following_and_the_bottom_starts_it_again() {
        let (commands, received) = async_channel::unbounded();
        let link = Link(commands);
        let mut tab = tab();
        tab.session = Some(SessionId(1));
        tab.take_rows(0, 0, rows(3_000..5_000), 3_000, 5_000);
        tab.move_to(&link, 4_000);
        assert!(!tab.follow);
        assert_eq!(sent(&received), ["line 4999"]);
        tab.move_to(&link, 3_100);
        tab.move_to(&link, 3_099);
        assert_eq!(sent(&received), ["row 3100"]);
        tab.move_to(&link, 100);
        assert_eq!(sent(&received), ["row 100"]);
        assert_eq!((tab.cursor, tab.cursor_line), (100, None));
        tab.take_rows(2_000, 0, rows(3_010..5_010), 3_010, 5_010);
        assert_eq!(tab.cursor, 100);
        tab.take_rows(2_000, 0, rows(0..2_000), 0, 5_010);
        assert_eq!((tab.cursor, tab.cursor_line), (100, Some(id(100))));
        tab.move_to(&link, usize::MAX);
        assert!(tab.follow);
        assert_eq!(sent(&received), ["latest"]);
    }

    #[test]
    fn following_stays_on_the_newest_line() {
        let mut tab = tab();
        assert_eq!(tab.take_rows(0, 0, rows(0..10), 0, 10), None);
        assert_eq!((tab.cursor, tab.cursor_line), (9, Some(id(9))));
        tab.take_rows(2, 8, rows(10..14), 2, 14);
        assert_eq!((tab.start, tab.rows.len(), tab.cursor), (2, 12, 13));
    }

    #[test]
    fn the_cursor_stays_on_its_line_when_rows_move() {
        let mut tab = tab();
        tab.take_rows(0, 0, rows(100..110), 0, 10);
        tab.follow = false;
        (tab.cursor, tab.cursor_line, tab.top) = (4, Some(id(104)), 2);
        tab.take_earlier(0, rows(95..100), 0, 15);
        assert_eq!((tab.cursor, tab.top), (9, 7));
        let shown: Vec<Row> = rows(95..110)
            .into_iter()
            .filter(|row| *row != self::row(104))
            .collect();
        tab.take_rows(15, 0, shown, 0, 14);
        assert_eq!(tab.cursor_line, Some(id(105)));
    }

    #[test]
    fn going_to_a_time_waits_for_the_rows_that_hold_it() {
        let (commands, received) = async_channel::unbounded();
        let link = Link(commands);
        let mut tab = tab();
        tab.session = Some(SessionId(1));
        tab.take_rows(0, 0, rows(5_000..6_000), 5_000, 9_000);
        tab.go_to_time(&link, 5_400);
        assert!(!tab.follow);
        assert_eq!((tab.cursor, tab.seek_at), (5_400, None));
        assert_eq!(sent(&received), ["line 5400"]);
        tab.go_to_time(&link, 100);
        assert_eq!(tab.seek_at, Some(100));
        assert_eq!(sent(&received), ["line 100", "row 4999"]);
        tab.take_rows(1_000, 0, rows(50..1_050), 50, 9_000);
        assert_eq!((tab.cursor_line, tab.seek_at), (Some(id(100)), None));
    }

    #[test]
    fn a_line_pushed_out_of_the_window_is_asked_for_once() {
        let mut tab = tab();
        tab.take_rows(0, 0, rows(0..10), 0, 10);
        tab.follow = false;
        (tab.cursor, tab.cursor_line) = (1, Some(id(1)));
        assert_eq!(tab.take_rows(10, 0, rows(500..510), 500, 510), Some(id(1)));
        assert_eq!(tab.take_rows(10, 0, rows(500..510), 500, 510), None);
        assert_eq!(tab.cursor, 500);
    }

    #[test]
    fn free_text_is_highlighted_and_field_terms_are_not() {
        let mut tab = tab();
        tab.fields.insert("status".into());
        tab.search.text = "status=500 Time(d)".into();
        let found = tab.highlighter().unwrap();
        assert!(found.is_match("request time(d) out"));
        assert!(!found.is_match("status=500"));
        tab.search.text = "status=500".into();
        assert!(tab.highlighter().is_none());
        tab.search = Search {
            text: "out$".into(),
            regex: true,
            match_case: true,
            only_matches: false,
            newer: false,
        };
        assert!(tab.highlighter().unwrap().is_match("timed out"));
    }
}
