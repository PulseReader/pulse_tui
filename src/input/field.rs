use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const SECRET_ROOM: usize = 1_024;

#[derive(Debug, Default)]
pub struct Input {
    text: String,
    cursor: usize,
}

impl Input {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            cursor: text.len(),
            text,
        }
    }

    pub fn secret() -> Self {
        Self {
            text: String::with_capacity(SECRET_ROOM),
            cursor: 0,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn before_cursor(&self) -> &str {
        &self.text[..self.cursor]
    }

    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    pub fn set(&mut self, text: String) {
        self.cursor = text.len();
        self.text = text;
    }

    pub fn insert(&mut self, added: &str) {
        let added: String = added
            .trim_end_matches(['\n', '\r'])
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        self.text.insert_str(self.cursor, &added);
        self.cursor += added.len();
    }

    fn back(&self) -> usize {
        self.before_cursor()
            .char_indices()
            .next_back()
            .map_or(0, |(at, _)| at)
    }

    fn forward(&self) -> usize {
        self.text[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |c| self.cursor + c.len_utf8())
    }

    fn word(&self) -> usize {
        let held = self.before_cursor().trim_end_matches([' ', '/']);
        held.rfind([' ', '/']).map_or(0, |at| at + 1)
    }

    pub fn key(&mut self, key: KeyEvent) -> bool {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('a') if control && !alt => self.cursor = 0,
            KeyCode::Char('e') if control && !alt => self.cursor = self.text.len(),
            KeyCode::Char('u') if control && !alt => {
                self.text.drain(..self.cursor);
                self.cursor = 0;
            }
            KeyCode::Char('k') if control && !alt => self.text.truncate(self.cursor),
            KeyCode::Char('h') if control && !alt => {
                if self.cursor > 0 {
                    self.cursor = self.back();
                    self.text.remove(self.cursor);
                }
            }
            KeyCode::Char('w') if control && !alt => {
                let from = self.word();
                self.text.drain(from..self.cursor);
                self.cursor = from;
            }
            KeyCode::Char(c) if !control || alt => {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            KeyCode::Backspace if alt => {
                let from = self.word();
                self.text.drain(from..self.cursor);
                self.cursor = from;
            }
            KeyCode::Backspace => {
                if self.cursor > 0 {
                    self.cursor = self.back();
                    self.text.remove(self.cursor);
                }
            }
            KeyCode::Delete => {
                if self.cursor < self.text.len() {
                    self.text.remove(self.cursor);
                }
            }
            KeyCode::Left => self.cursor = self.back(),
            KeyCode::Right => self.cursor = self.forward(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(input: &mut Input, code: KeyCode, modifiers: KeyModifiers) {
        input.key(KeyEvent::new(code, modifiers));
    }

    #[test]
    fn edits_around_the_cursor() {
        let mut input = Input::new("web:/var/log/ü");
        press(&mut input, KeyCode::Backspace, KeyModifiers::NONE);
        assert_eq!(input.text(), "web:/var/log/");
        press(&mut input, KeyCode::Char('w'), KeyModifiers::CONTROL);
        assert_eq!(input.text(), "web:/var/");
        press(&mut input, KeyCode::Home, KeyModifiers::NONE);
        press(&mut input, KeyCode::Delete, KeyModifiers::NONE);
        press(&mut input, KeyCode::Char('W'), KeyModifiers::SHIFT);
        input.insert("x\x1b\n");
        assert_eq!(input.text(), "Wxeb:/var/");
        assert_eq!(input.before_cursor(), "Wx");
    }
}
