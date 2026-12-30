use std::{borrow::Cow, iter::Peekable, str::Chars};

fn unwanted(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn skip_sequence(chars: &mut Peekable<Chars>) {
    match chars.peek() {
        Some('[') => {
            chars.next();
            skip_parameters(chars);
        }
        Some(']' | 'P' | 'X' | '^' | '_') => {
            chars.next();
            while let Some(c) = chars.next() {
                if c == '\x07' || c == '\u{9c}' {
                    break;
                }
                if c == '\x1b' {
                    chars.next_if_eq(&'\\');
                    break;
                }
            }
        }
        Some(_) => {
            while chars.next_if(|c| (' '..='/').contains(c)).is_some() {}
            chars.next();
        }
        None => {}
    }
}

fn skip_parameters(chars: &mut Peekable<Chars>) {
    for c in chars.by_ref() {
        if ('@'..='~').contains(&c) {
            break;
        }
    }
}

pub fn clean(text: &str) -> Cow<'_, str> {
    scrub(text, false)
}

pub fn for_copy(text: &str) -> Cow<'_, str> {
    scrub(text, true)
}

fn scrub(text: &str, layout: bool) -> Cow<'_, str> {
    let kept = |c: char| layout && matches!(c, '\n' | '\t');
    if !text.chars().any(|c| unwanted(c) && !kept(c)) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => skip_sequence(&mut chars),
            '\u{9b}' => skip_parameters(&mut chars),
            c if kept(c) => out.push(c),
            '\t' => out.push_str("    "),
            c if unwanted(c) => {}
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

pub fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub fn compact(count: usize) -> String {
    match count {
        0..10_000 => grouped(count),
        10_000..1_000_000 => format!("{}k", count / 1_000),
        _ => format!("{:.1}M", count as f64 / 1_000_000.0),
    }
}

pub fn counted(count: usize, noun: &str) -> String {
    let many = if count == 1 {
        noun.to_string()
    } else if noun.ends_with("ch") {
        format!("{noun}es")
    } else {
        format!("{noun}s")
    };
    format!("{} {many}", grouped(count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_in_a_log_can_drive_the_terminal() {
        for (held, shown) in [
            ("plain", "plain"),
            ("\x1b[31mred\x1b[0m", "red"),
            ("\x1b]0;title\x07after", "after"),
            ("\x1b]52;c;aGk=\x1b\\after", "after"),
            ("\u{9b}2Jgone", "gone"),
            ("a\tb\r\x08", "a    b"),
            ("\x1b(Bx\x1b", "x"),
            ("evil\u{202e}txt", "eviltxt"),
        ] {
            assert_eq!(clean(held), shown, "{held:?}");
        }
        assert_eq!(for_copy("a\tb\r\n\x1b[1mc"), "a\tb\nc");
    }

    #[test]
    fn counts_read_easily() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(compact(9_999), "9,999");
        assert_eq!(compact(84_120), "84k");
        assert_eq!(compact(2_450_000), "2.5M");
        assert_eq!(counted(1, "line"), "1 line");
        assert_eq!(counted(2, "match"), "2 matches");
    }
}
