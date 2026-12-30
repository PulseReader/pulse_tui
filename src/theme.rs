use ratatui::style::{Color, Modifier, Style};

pub fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

pub fn accent() -> Style {
    Style::new().fg(Color::Green)
}

pub fn selected() -> Style {
    Style::new().fg(Color::White).bg(Color::Blue)
}

pub fn resting() -> Style {
    Style::new().fg(Color::White).bg(Color::DarkGray)
}

pub fn held() -> Style {
    Style::new()
        .fg(Color::White)
        .bg(Color::Blue)
        .add_modifier(Modifier::BOLD)
}

pub fn matched() -> Style {
    Style::new().fg(Color::Black).bg(Color::Yellow)
}

pub fn bad() -> Style {
    Style::new().fg(Color::Red)
}

pub fn hovered() -> Style {
    Style::new().add_modifier(Modifier::UNDERLINED)
}

pub fn pressed() -> Style {
    Style::new().add_modifier(Modifier::REVERSED)
}

pub fn border(focused: bool) -> Style {
    if focused { accent() } else { dim() }
}

pub fn switched_on() -> Style {
    Style::new()
        .fg(Color::Black)
        .bg(Color::Green)
        .add_modifier(Modifier::BOLD)
}

pub fn level_style(severity: u16) -> Style {
    let strong = |back| {
        Style::new()
            .fg(Color::White)
            .bg(back)
            .add_modifier(Modifier::BOLD)
    };
    match severity {
        50.. => strong(Color::Magenta),
        40.. => strong(Color::Red),
        30.. => Style::new().fg(Color::Yellow),
        20.. => Style::new().fg(Color::Green),
        _ => dim(),
    }
}

pub fn level_color(name: &str) -> Color {
    match name {
        "Fatal" => Color::Magenta,
        "Error" => Color::Red,
        "Warn" => Color::Yellow,
        "Info" => Color::Green,
        "" => Color::Gray,
        _ => Color::DarkGray,
    }
}
