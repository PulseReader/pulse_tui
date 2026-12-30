use pulse_core::FileId;
use ratatui::layout::{Position, Rect};

use crate::app::action::Action;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Close,
    Accept,
    Cancel,
    All,
    Folder,
    Up,
    Change,
    Add,
    Remove,
    Reset,
    ResetAll,
    Save,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    Tab(usize),
    CloseTab(usize),
    Act(Action),
    SearchBox,
    RegexSwitch,
    CaseSwitch,
    Timeline,
    Row(usize),
    LogPanel,
    Scrollbar,
    File(FileId),
    OnlyFile(FileId),
    FilePanel,
    Level(String),
    OnlyLevel(String),
    LevelPanel,
    DetailPanel,
    Field(usize),
    Item(usize),
    Popup,
    Button(Button),
    Saved(usize),
    DeleteSaved(usize),
    HomeInput,
}

#[derive(Default)]
pub struct Hits {
    spots: Vec<(Rect, Spot)>,
}

impl Hits {
    pub fn clear(&mut self) {
        self.spots.clear();
    }

    pub fn add(&mut self, area: Rect, spot: Spot) {
        if area.width > 0 && area.height > 0 {
            self.spots.push((area, spot));
        }
    }

    pub fn at(&self, column: u16, row: u16) -> Option<&Spot> {
        let point = Position::new(column, row);
        self.spots
            .iter()
            .rev()
            .find(|(area, _)| area.contains(point))
            .map(|(_, spot)| spot)
    }

    pub fn area(&self, wanted: &Spot) -> Option<Rect> {
        self.spots
            .iter()
            .rev()
            .find(|(_, spot)| spot == wanted)
            .map(|(area, _)| *area)
    }

    pub fn iter(&self) -> impl Iterator<Item = &(Rect, Spot)> {
        self.spots.iter()
    }

    pub fn above(&self, wanted: &Spot) -> impl Iterator<Item = &(Rect, Spot)> {
        let from = self.spots.iter().rposition(|(_, spot)| spot == wanted);
        self.spots[from.map_or(self.spots.len(), |at| at + 1)..].iter()
    }

    pub fn rows(&self) -> Option<(usize, usize)> {
        let rows = self.spots.iter().filter_map(|(_, spot)| match spot {
            Spot::Row(row) => Some(*row),
            _ => None,
        });
        Some((rows.clone().min()?, rows.max()?))
    }

    pub fn panel(&self, column: u16, row: u16) -> Option<&Spot> {
        let point = Position::new(column, row);
        self.spots
            .iter()
            .rev()
            .filter(|(area, _)| area.contains(point))
            .map(|(_, spot)| spot)
            .find(|spot| {
                matches!(
                    spot,
                    Spot::LogPanel
                        | Spot::FilePanel
                        | Spot::LevelPanel
                        | Spot::DetailPanel
                        | Spot::Timeline
                        | Spot::Popup
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_thing_drawn_wins() {
        let mut hits = Hits::default();
        hits.add(Rect::new(0, 0, 10, 10), Spot::LogPanel);
        hits.add(Rect::new(0, 3, 10, 1), Spot::Row(7));
        hits.add(Rect::new(8, 3, 2, 1), Spot::Scrollbar);
        assert_eq!(hits.at(1, 3), Some(&Spot::Row(7)));
        assert_eq!(hits.at(9, 3), Some(&Spot::Scrollbar));
        assert_eq!(hits.at(1, 4), Some(&Spot::LogPanel));
        assert_eq!(hits.at(11, 4), None);
        assert_eq!(hits.panel(1, 3), Some(&Spot::LogPanel));
        assert_eq!(hits.area(&Spot::Row(7)), Some(Rect::new(0, 3, 10, 1)));
    }
}
