use std::path::Path;

use ratatui::{
    Frame,
    crossterm::event::KeyCode,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::Line as Shown,
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::action::Action,
    app::{App, Modal},
    input::hit::{Button, Spot},
    input::keymap::{self, Command, command_for},
    input::ring::{self, Zone},
    store::Saved,
    ui::popups::{field, prompt_line},
    ui::rows::{fit, fit_short},
    ui::strip::Strip,
    ui::text::clean,
    ui::theme::{bold, dim, hovered, selected},
    ui::{footer, header},
};

fn hints(app: &App) -> String {
    let keys = &app.keys;
    let pair = |key: String, what: &str| (key, what.to_string());
    let parts = if app.button.is_some() {
        vec![
            pair("Enter".into(), "press"),
            pair(keys.show(Command::NextSection), "next"),
            pair(keys.show(Command::PrevSection), "back"),
            pair("Esc".into(), "back"),
        ]
    } else if app.home.typing {
        let help = keys
            .keys(command_for(Action::Help))
            .iter()
            .find(|held| held.len() == 1 && !matches!(held[0].code, KeyCode::Char(_)))
            .map_or_else(String::new, |held| keymap::shown(held));
        vec![
            pair("Enter".into(), "opens"),
            pair("Tab".into(), "completes or moves on"),
            pair("Ctrl-O".into(), "browse"),
            pair("↓".into(), "saved"),
            pair("Esc".into(), "leaves"),
            pair(help, "help"),
        ]
    } else {
        vec![
            pair("Enter".into(), "opens"),
            pair("d".into(), "deletes"),
            pair("i".into(), "types a path"),
            pair("b".into(), "browse"),
            pair(keys.show(Command::NextSection), "buttons"),
            pair(keys.show(Command::Colon), "command"),
            pair("?".into(), "help"),
            pair(keys.hint(Action::Quit), "quits"),
        ]
    };
    let told: Vec<String> = parts
        .into_iter()
        .filter(|(key, _)| !key.is_empty())
        .map(|(key, what)| format!("{key} {what}"))
        .collect();
    told.join("  ")
}

fn summary(saved: &Saved) -> String {
    let places: Vec<String> = saved
        .sources
        .iter()
        .map(|source| {
            let path = Path::new(&source.folder).join(&source.name);
            match &source.server {
                Some(server) => format!("{server}:{}", path.display()),
                None => path.display().to_string(),
            }
        })
        .collect();
    clean(&places.join(", ")).into_owned()
}

pub fn home(frame: &mut Frame, app: &mut App, area: Rect) {
    let below = footer(app, area.width, &hints(app));
    let below_rows = match app.modal {
        Some(Modal::Prompt { .. }) => 1,
        _ => below.len() as u16,
    };
    let [top, _, ask, typed, _, title, list, bottom] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(below_rows),
    ])
    .areas(area);
    header(frame, app, top);
    frame.render_widget(
        Shown::from(" Open a log file, a folder, or a server path like user@host:/var/log"),
        ask,
    );
    let [input, buttons] =
        Layout::horizontal([Constraint::Min(10), Constraint::Length(22)]).areas(typed);
    app.hits.add(input, Spot::HomeInput);
    if app.home.typing && app.modal.is_none() && app.button.is_none() {
        field(frame, input, " › ", &app.home.input, false, "");
    } else {
        let text = format!(" › {}", clean(app.home.input.text()));
        frame.render_widget(
            Shown::styled(fit_short(&text, input.width.into()), dim()),
            input,
        );
    }
    let focused = app.held(Zone::Open);
    let mut strip =
        Strip::new(buttons, &mut app.hits, app.hover.as_ref()).holding(focused.as_ref());
    strip.gap(1);
    strip.button("Open", false, Spot::Button(Button::Accept));
    strip.gap(1);
    strip.button("Browse…", false, Spot::Button(Button::Folder));
    strip.render(frame);
    let count = app.home.saved.len();
    if count == 0 {
        let keep = match app.keys.hint(Action::Save) {
            key if key.is_empty() => "type :w NAME".into(),
            key => format!("press {key}"),
        };
        frame.render_widget(
            Shown::styled(
                format!(" Nothing saved yet. Open some logs, then {keep} to keep them here."),
                dim(),
            ),
            title,
        );
    } else {
        frame.render_widget(Shown::styled(" Saved projects", bold()), title);
    }
    let height = usize::from(list.height);
    let from = (app.home.at + 1).saturating_sub(height);
    let names = app.home.saved.iter().map(|saved| saved.name.width());
    let widest = names.max().unwrap_or(0).min(24);
    let mut lines = Vec::new();
    for (index, saved) in app.home.saved.iter().enumerate().skip(from).take(height) {
        let row = Rect::new(list.x, list.y + (index - from) as u16, list.width, 1);
        app.hits.add(row, Spot::Saved(index));
        let spot = Spot::Saved(index);
        let delete = Spot::DeleteSaved(index);
        let held = app.held(Zone::Saved);
        let on_delete = held == Some(delete.clone());
        let chosen =
            index == app.home.at && (on_delete || !app.home.typing && app.button.is_none());
        let over = app.hover.as_ref() == Some(&spot) || app.hover.as_ref() == Some(&delete);
        let base = if chosen {
            selected()
        } else if over {
            hovered()
        } else {
            Style::new()
        };
        let name = format!("   {}  ", fit(&clean(&saved.name), widest));
        let room = usize::from(list.width).saturating_sub(name.width() + 5);
        let about = fit(&summary(saved), room);
        lines.push((row, name, about, base, delete, chosen || over));
    }
    let focused = app.held(Zone::Saved);
    for (row, name, about, base, delete, lit) in lines {
        let mut strip =
            Strip::new(row, &mut app.hits, app.hover.as_ref()).holding(focused.as_ref());
        strip.text(name, base.patch(bold()));
        strip.text(about, if lit { base } else { dim() });
        if lit {
            strip.text(" ", base);
            strip.link(" × ", base, delete);
        }
        strip.render(frame);
    }
    match &app.modal {
        Some(Modal::Prompt { kind, input }) => prompt_line(frame, bottom, *kind, input),
        _ => frame.render_widget(Paragraph::new(below), bottom),
    }
    let areas = [
        (Zone::Input, input),
        (Zone::Open, buttons),
        (Zone::Saved, list),
        (Zone::Header, top),
    ];
    app.ring = ring::stops(&app.hits, &areas, app.home.at);
}
