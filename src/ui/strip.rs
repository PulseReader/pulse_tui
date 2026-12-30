use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line as Shown, Span},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    input::hit::{Hits, Spot},
    ui::rows::cut,
    ui::theme::{dim, held, hovered, pressed, switched_on},
};

pub struct Strip<'a> {
    spans: Vec<Span<'static>>,
    used: usize,
    area: Rect,
    hits: &'a mut Hits,
    hover: Option<&'a Spot>,
    held: Option<&'a Spot>,
}

impl<'a> Strip<'a> {
    pub fn new(area: Rect, hits: &'a mut Hits, hover: Option<&'a Spot>) -> Self {
        Self {
            spans: Vec::new(),
            used: 0,
            area,
            hits,
            hover,
            held: None,
        }
    }

    pub fn holding(mut self, held: Option<&'a Spot>) -> Self {
        self.held = held;
        self
    }

    pub fn used(&self) -> usize {
        self.used
    }

    pub fn left(&self) -> usize {
        usize::from(self.area.width).saturating_sub(self.used)
    }

    pub fn text(&mut self, text: impl Into<String>, style: Style) {
        let text = text.into();
        self.used += text.width();
        self.spans.push(Span::styled(text, style));
    }

    pub fn gap(&mut self, cells: usize) {
        self.text(" ".repeat(cells), Style::new());
    }

    pub fn filled(&mut self, upto: usize, style: Style) {
        let cells = upto.saturating_sub(self.used);
        self.text(" ".repeat(cells), style);
    }

    fn record(&mut self, width: usize, spot: Spot) {
        let from = self.used.min(usize::from(self.area.width));
        let width = width.min(usize::from(self.area.width) - from);
        let area = Rect::new(
            self.area.x + from as u16,
            self.area.y,
            width as u16,
            self.area.height.min(1),
        );
        self.hits.add(area, spot);
    }

    pub fn link(&mut self, text: impl Into<String>, style: Style, spot: Spot) {
        let text = text.into();
        let style = if self.held == Some(&spot) {
            held()
        } else if self.hover == Some(&spot) {
            style.patch(hovered())
        } else {
            style
        };
        self.record(text.width(), spot);
        self.text(text, style);
    }

    pub fn button(&mut self, label: &str, on: bool, spot: Spot) {
        let over = self.hover == Some(&spot);
        let focused = self.held == Some(&spot);
        let style = match (focused, over, on) {
            (true, _, _) => held(),
            (false, true, _) => pressed(),
            (false, false, true) => switched_on(),
            (false, false, false) => Style::new(),
        };
        let filled = on || over || focused;
        let edge = if filled { style } else { dim() };
        let (open, close) = if filled { (" ", " ") } else { ("[", "]") };
        self.record(label.width() + 2, spot);
        self.text(open, edge);
        self.text(label.to_string(), style);
        self.text(close, edge);
    }

    pub fn render(self, frame: &mut Frame) {
        let width = usize::from(self.area.width);
        let line = Shown::from(cut(self.spans, 0, width));
        frame.render_widget(line, self.area);
    }
}
