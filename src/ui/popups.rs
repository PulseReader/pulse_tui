use pulse_core::Question;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    style::{Color, Style},
    text::{Line as Shown, Span},
    widgets::{Block, Clear, Paragraph},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::act::PRESETS,
    app::action::{self, Action},
    app::browse::{Browser, Kind},
    app::{App, Modal, Prompt, file_rows, level_rows},
    input::Input,
    input::hit::{Button, Spot},
    input::keymap::{self, Binding, Command, Keymap},
    ui::editor,
    ui::list::{file_names, marked},
    ui::rows::{Column, cut, fit, fit_short, tail, wrapped},
    ui::side,
    ui::strip::Strip,
    ui::text::{clean, counted, grouped},
    ui::theme::{accent, bold, dim, hovered, selected},
};

pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width.saturating_sub(2)).max(1);
    let height = height.min(area.height.saturating_sub(2)).max(1);
    Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

fn placed(area: Rect, x: u16, y: u16, width: u16, height: u16) -> Rect {
    let width = width.min(area.width).max(1);
    let height = height.min(area.height).max(1);
    let x = x.min(area.right().saturating_sub(width));
    let y = if y + height > area.bottom() {
        y.saturating_sub(height + 1)
            .min(area.bottom().saturating_sub(height))
    } else {
        y
    };
    Rect::new(x.max(area.x), y.max(area.y), width, height)
}

pub fn popup(frame: &mut Frame, app: &mut App, spot: Rect, title: &str, close: bool) -> Rect {
    frame.render_widget(Clear, spot);
    let block = Block::bordered()
        .border_style(accent())
        .title(Span::styled(format!(" {title} "), bold()));
    let inside = block.inner(spot);
    frame.render_widget(block, spot);
    app.hits.add(spot, Spot::Popup);
    if close && spot.width > title.width() as u16 + 9 {
        let at = Rect::new(spot.right() - 5, spot.y, 3, 1);
        let style = if app.hover == Some(Spot::Button(Button::Close)) {
            Style::new().add_modifier(ratatui::style::Modifier::REVERSED)
        } else {
            bold()
        };
        frame.render_widget(Span::styled(" × ", style), at);
        app.hits.add(at, Spot::Button(Button::Close));
    }
    Rect::new(
        inside.x + 1,
        inside.y,
        inside.width.saturating_sub(2),
        inside.height,
    )
}

pub fn row_at(area: Rect, row: usize) -> Rect {
    Rect::new(area.x, area.y + row as u16, area.width, 1)
}

pub fn item_line(
    frame: &mut Frame,
    app: &mut App,
    at: Rect,
    index: usize,
    chosen: bool,
    left: Vec<Span<'static>>,
    right: &str,
) {
    let spot = Spot::Item(index);
    let width = usize::from(at.width);
    let right_width = right.width();
    let mut spans = cut(left, 0, width.saturating_sub(right_width + 1));
    let used: usize = spans.iter().map(|span| span.content.width()).sum();
    spans.push(Span::raw(
        " ".repeat(width.saturating_sub(used + right_width)),
    ));
    spans.push(Span::styled(right.to_string(), dim()));
    let line = if chosen {
        marked(spans, width, selected(), false)
    } else if app.hover.as_ref() == Some(&spot) {
        Shown::from(spans).patch_style(hovered())
    } else {
        Shown::from(spans)
    };
    frame.render_widget(line, at);
    app.hits.add(at, spot);
}

fn menu(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    x: u16,
    y: u16,
    at: usize,
    items: &[crate::app::MenuItem],
) {
    let widest = items
        .iter()
        .map(|item| item.label.width() + item.key.width() + 3)
        .max()
        .unwrap_or(10);
    let spot = placed(
        area,
        x,
        y,
        (widest + 4).min(64) as u16,
        items.len() as u16 + 2,
    );
    let inside = popup(frame, app, spot, "Actions", false);
    let height = usize::from(inside.height);
    let from = (at + 1).saturating_sub(height);
    for (row, item) in items.iter().enumerate().skip(from).take(height) {
        let line = vec![Span::raw(item.label.clone())];
        item_line(
            frame,
            app,
            row_at(inside, row - from),
            row,
            row == at,
            line,
            &item.key,
        );
    }
}

fn palette(frame: &mut Frame, app: &mut App, area: Rect, input: &Input, at: usize) {
    let found = action::matching(input.text());
    let height = (area.height.saturating_sub(4)).min(22);
    let width = area.width.saturating_sub(4).min(64);
    let spot = Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + 2.min(area.height.saturating_sub(height)),
        width,
        height,
    );
    let inside = popup(frame, app, spot, "Commands", true);
    if inside.height < 3 {
        return;
    }
    field(frame, row_at(inside, 0), "› ", input, false, "");
    if input.text().is_empty() {
        let hint = Rect::new(inside.x + 2, inside.y, inside.width.saturating_sub(2), 1);
        frame.render_widget(Shown::styled("type to find a command", dim()), hint);
    }
    let list = Rect::new(inside.x, inside.y + 2, inside.width, inside.height - 2);
    let visible = usize::from(list.height);
    let at = at.min(found.len().saturating_sub(1));
    let from = (at + 1).saturating_sub(visible);
    if found.is_empty() {
        frame.render_widget(Shown::styled("No command matches.", dim()), list);
    }
    for (row, action) in found.iter().enumerate().skip(from).take(visible) {
        let key = app.keys.hint(*action);
        item_line(
            frame,
            app,
            row_at(list, row - from),
            row,
            row == at,
            vec![Span::raw(action.name())],
            &key,
        );
    }
}

fn times(frame: &mut Frame, app: &mut App, area: Rect, at: usize, input: &Input) {
    let now = app
        .tab()
        .map(|tab| tab.range_label.clone())
        .filter(|label| !label.is_empty())
        .unwrap_or_else(|| "all times".into());
    let (width, height) = (46, PRESETS.len() as u16 + 7);
    let spot = app.hits.area(&Spot::Act(Action::Time)).map_or_else(
        || centered(area, width, height),
        |button| placed(area, button.x, button.y + 1, width, height),
    );
    let inside = popup(frame, app, spot, "Time range", true);
    let typing = !input.text().trim().is_empty();
    for (row, (name, _)) in PRESETS.iter().enumerate() {
        if row >= usize::from(inside.height) {
            break;
        }
        item_line(
            frame,
            app,
            row_at(inside, row),
            row,
            row == at && !typing,
            vec![Span::raw(*name)],
            "",
        );
    }
    let typed = PRESETS.len() + 1;
    if usize::from(inside.height) > typed {
        field(frame, row_at(inside, typed), "or type: ", input, false, "");
    }
    for (row, note) in [
        (typed + 1, "like 2h, 10:00 to 11:00, since 9:00".into()),
        (typed + 3, format!("Showing now: {}", clean(&now))),
    ] {
        if usize::from(inside.height) > row {
            frame.render_widget(
                Shown::styled(fit_short(&note, inside.width.into()), dim()),
                row_at(inside, row),
            );
        }
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} kB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

fn browser(frame: &mut Frame, app: &mut App, area: Rect, browser: &Browser) {
    let spot = centered(
        area,
        area.width.saturating_sub(6).min(92),
        area.height.saturating_sub(4).min(32),
    );
    let inside = popup(frame, app, spot, "Open logs", true);
    if inside.height < 6 {
        return;
    }
    let [place, typed, _, list, note, buttons] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inside);
    let folder = clean(&browser.folder.to_string_lossy()).into_owned();
    let shown = if folder.width() > usize::from(place.width) {
        format!("…{}", tail(&folder, usize::from(place.width) - 1))
    } else {
        folder
    };
    frame.render_widget(Shown::styled(shown, bold()), place);
    field(frame, typed, "› ", &browser.input, false, "");
    if browser.input.text().is_empty() {
        let hint = Rect::new(typed.x + 2, typed.y, typed.width.saturating_sub(2), 1);
        frame.render_widget(
            Shown::styled(
                "type to filter, or a path or user@host:/path and Enter",
                dim(),
            ),
            hint,
        );
    }
    let entries = browser.shown();
    let visible = usize::from(list.height);
    let from = (browser.at + 1).saturating_sub(visible);
    if let Some(problem) = &browser.problem {
        frame.render_widget(Shown::styled(clean(problem).into_owned(), dim()), list);
    } else if entries.is_empty() {
        let why = if browser.is_path() {
            "Press Enter to open that."
        } else {
            "Nothing matches."
        };
        frame.render_widget(Shown::styled(why, dim()), list);
    }
    let name_width = usize::from(list.width).saturating_sub(30).max(16);
    for (row, entry) in entries.iter().enumerate().skip(from).take(visible) {
        let name = clean(&entry.name);
        let line = match &entry.kind {
            Kind::Up => vec![Span::raw("    "), Span::styled("..  up a folder", dim())],
            Kind::Folder => vec![
                Span::raw("    "),
                Span::styled(format!("{name}/"), Style::new().fg(Color::Cyan)),
            ],
            Kind::Log { set, likely } => {
                let ticked = browser.ticked.contains(&entry.name);
                let mark = if ticked { "[x] " } else { "[ ] " };
                let style = if *likely { Style::new() } else { dim() };
                let bytes = set.files.iter().map(|file| file.size).sum();
                let files = if set.files.len() > 1 {
                    counted(set.files.len(), "file")
                } else {
                    String::new()
                };
                vec![
                    Span::styled(mark, if ticked { accent() } else { Style::new() }),
                    Span::styled(fit(&name, name_width), style),
                    Span::styled(format!("  {files:>9}  {:>9}", size(bytes)), dim()),
                ]
            }
        };
        item_line(
            frame,
            app,
            row_at(list, row - from),
            row,
            row == browser.at,
            line,
            "",
        );
    }
    let ticked = browser.ticked.len();
    let tip = if ticked > 0 {
        format!("{} ticked. Enter opens them.", counted(ticked, "log"))
    } else {
        "Click ticks, double-click opens, → enters a folder, ← goes up.".into()
    };
    frame.render_widget(Shown::styled(tip, dim()), note);
    let open = if ticked > 0 {
        format!("Open {ticked}")
    } else {
        "Open".into()
    };
    let held = app.choice.clone();
    let mut strip = Strip::new(buttons, &mut app.hits, app.hover.as_ref()).holding(held.as_ref());
    strip.button(&open, ticked > 0, Spot::Button(Button::Accept));
    strip.gap(1);
    strip.button("Whole folder", false, Spot::Button(Button::Folder));
    strip.gap(1);
    strip.button("Tick all", false, Spot::Button(Button::All));
    strip.gap(1);
    strip.button("Up", false, Spot::Button(Button::Up));
    strip.gap(1);
    strip.button("Cancel", false, Spot::Button(Button::Cancel));
    strip.render(frame);
}

struct Ticks {
    title: String,
    rows: Vec<(bool, String)>,
    at: usize,
    accept: Option<&'static str>,
}

fn ticks(frame: &mut Frame, app: &mut App, area: Rect, shown: Ticks) {
    let widest = shown
        .rows
        .iter()
        .map(|row| row.1.width())
        .max()
        .unwrap_or(0);
    let width = (widest.max(shown.title.width() + 6).max(36) + 8).min(100) as u16;
    let spot = centered(area, width, shown.rows.len() as u16 + 4);
    let inside = popup(frame, app, spot, &shown.title, true);
    let height = usize::from(inside.height.saturating_sub(2));
    let from = (shown.at + 1).saturating_sub(height);
    for (index, (on, text)) in shown.rows.into_iter().enumerate().skip(from).take(height) {
        let mark = if on { "[x] " } else { "[ ] " };
        item_line(
            frame,
            app,
            row_at(inside, index - from),
            index,
            index == shown.at,
            vec![Span::raw(mark), Span::raw(text)],
            "",
        );
    }
    if inside.height < 2 {
        return;
    }
    let foot = row_at(inside, usize::from(inside.height) - 1);
    let held = app.choice.clone();
    let mut strip = Strip::new(foot, &mut app.hits, app.hover.as_ref()).holding(held.as_ref());
    if let Some(accept) = shown.accept {
        strip.button(accept, true, Spot::Button(Button::Accept));
        strip.gap(1);
        strip.button("All", false, Spot::Button(Button::All));
        strip.gap(1);
        strip.button("Cancel", false, Spot::Button(Button::Cancel));
    } else {
        strip.button("Done", false, Spot::Button(Button::Close));
        strip.text("  Space shows or hides, a all", dim());
    }
    strip.render(frame);
}

const KEY_ROOM: usize = 18;

type Rows = Vec<(Option<String>, String)>;

fn packed(items: impl Iterator<Item = String>) -> String {
    let mut out = String::new();
    for item in items {
        if !out.is_empty() {
            if out.width() + 1 + item.width() > KEY_ROOM {
                break;
            }
            out.push(' ');
        }
        out.push_str(&item);
    }
    out
}

fn named(keys: &Keymap, commands: &[Command]) -> String {
    if let [only] = commands {
        return packed(keys.keys(*only).iter().map(|keys| keymap::shown(keys)));
    }
    let first: Vec<&Binding> = commands
        .iter()
        .filter_map(|&command| keys.keys(command).first())
        .collect();
    if first.is_empty() {
        return String::new();
    }
    let prefixed = first.len() > 2
        && keymap::shown(first[0]).contains(' ')
        && first
            .iter()
            .all(|keys| keys.len() == 2 && keys[0] == first[0][0]);
    let mut out = if prefixed {
        let ends: Vec<String> = first.iter().map(|keys| keymap::shown(&keys[1..])).collect();
        format!("{} {}", keymap::shown(&first[0][..1]), ends.join(" "))
    } else {
        let all: Vec<String> = commands
            .iter()
            .map(|&command| Some(keys.show(command)).filter(|shown| !shown.is_empty()))
            .map(|shown| shown.unwrap_or_else(|| "—".into()))
            .collect();
        all.join(" ")
    };
    let second: Vec<String> = commands
        .iter()
        .filter_map(|&command| keys.keys(command).get(1))
        .map(|keys| keymap::shown(keys))
        .collect();
    if second.len() == commands.len() {
        let more = second.join(" ");
        if out.width() + 2 + more.width() <= KEY_ROOM {
            out = format!("{out}  {more}");
        }
    }
    out
}

fn help_table(keys: &Keymap) -> Vec<(&'static str, Rows)> {
    use Command::{
        Colon, Down, HalfDown, HalfUp, Left, Level, LineBottom, LineEnd, LineMiddle, LineStart,
        LineTop, NextMatch, NextSection, PageDown, PageUp, PanelDown, PanelLeft, PanelNext,
        PanelRight, PanelUp, Percent, PrevMatch, PrevSection, Right, ScreenBottom, ScreenMiddle,
        ScreenTop, ScrollDown, ScrollUp, SearchNewer, SearchOlder, Up, Wider,
    };
    let act = keymap::command_for;
    let show = |action| keys.show(keymap::command_for(action));
    let bound = |commands: &[Command], what: &str| (Some(named(keys, commands)), what.to_string());
    let fixed = |key: &str, what: &str| (Some(key.to_string()), what.to_string());
    let more = |what: &str| (None, what.to_string());
    let levels = [Action::Levels]
        .map(show)
        .into_iter()
        .chain([Level(1), Level(5), Level(0)].map(|level| keys.show(level)))
        .collect::<Vec<_>>();
    let levels = match levels.as_slice() {
        [all, first, last, other] if !first.is_empty() && !last.is_empty() => {
            format!("{all}  {first}-{last} {other}")
        }
        _ => show(Action::Levels),
    };
    let chart = format!(
        "{} move, Enter go there, {} select a range",
        keys.together(&[Left, Right]),
        show(Action::Select)
    );
    let copy = show(Action::Copy);
    vec![
        (
            "Mouse",
            vec![
                fixed("click", "select a line, show or hide, press a button"),
                fixed("drag", "select lines, or a time range on the timeline"),
                fixed("double-click", "open the whole line"),
                fixed("right-click", "actions for what’s under the pointer"),
                fixed("wheel", "scroll what’s under the pointer"),
            ],
        ),
        (
            "Move",
            vec![
                bound(&[Down, Up], "one line; a number first repeats it"),
                bound(&[Left, Right], "scroll sideways"),
                bound(&[LineStart, LineEnd], "start and end of the line"),
                bound(
                    &[act(Action::Top), act(Action::Bottom)],
                    "first, newest line; 12 first: line 12",
                ),
                bound(&[Percent], "after a number: that far through"),
                bound(&[HalfDown, HalfUp], "half a page"),
                bound(&[PageDown, PageUp], "a page"),
                bound(
                    &[ScrollDown, ScrollUp],
                    "scroll without moving the selection",
                ),
                bound(
                    &[ScreenTop, ScreenMiddle, ScreenBottom],
                    "top, middle, bottom line on screen",
                ),
                bound(
                    &[LineTop, LineMiddle, LineBottom],
                    "put this line at the top, middle, bottom",
                ),
                bound(&[act(Action::Follow)], "follow new lines on or off"),
            ],
        ),
        (
            "Buttons and panels",
            vec![
                bound(&[act(Action::Menu)], "right-click what has focus"),
                bound(
                    &[NextSection, PrevSection],
                    "next or previous panel and button",
                ),
                fixed("Enter Space", "press the button"),
                bound(&[Left, Right], "the button beside it"),
                fixed("Esc", "back to the panel"),
                bound(
                    &[PanelLeft, PanelDown, PanelUp, PanelRight, PanelNext],
                    "move between panels",
                ),
                fixed("timeline", &chart),
            ],
        ),
        (
            "Find",
            vec![
                bound(
                    &[SearchNewer, SearchOlder],
                    "search towards newer lines, towards older",
                ),
                more("words, or fields: level=error status>=500"),
                more("Ctrl-R regex, Ctrl-T match case"),
                bound(&[NextMatch, PrevMatch], "the same way again, the other way"),
                bound(&[act(Action::OnlyMatches)], "show only matches"),
                bound(&[act(Action::Time)], "time range"),
                bound(
                    &[act(Action::Around), Wider, Command::Narrower],
                    "lines around this one, wider, narrower",
                ),
                (Some(levels), "levels".into()),
                bound(&[act(Action::Files)], "files"),
                fixed("Esc", "undo the last of these"),
            ],
        ),
        (
            "Read",
            vec![
                bound(&[Command::OpenLine], "the whole line and its fields"),
                bound(&[act(Action::Select)], "select lines"),
                bound(
                    &[act(Action::Copy)],
                    &format!("copy the message; 3{copy}{copy} copies three"),
                ),
                bound(&[act(Action::CopyLine)], "copy the line as written"),
                bound(
                    &[act(Action::Details), act(Action::Sidebar)],
                    "details panel, side panel",
                ),
                bound(
                    &[act(Action::Columns)],
                    "choose columns: time, level, file, fields",
                ),
                bound(
                    &[act(Action::Wrap), act(Action::Fields), act(Action::Utc)],
                    "wrap, fields, local time or UTC",
                ),
            ],
        ),
        (
            "In the side panel",
            vec![
                bound(&[Down, Up, act(Action::Top), act(Action::Bottom)], "move"),
                fixed("Space Enter a", "show or hide, only this one, all"),
                fixed("1-5 0", "in Levels: show or hide that level"),
                fixed(
                    format!("Enter {copy}").trim_end(),
                    "in details: filter by a field, copy it",
                ),
            ],
        ),
        (
            "Commands",
            vec![
                bound(&[Colon], "type a command, such as these"),
                fixed(":q :qa", "close the tab, quit"),
                fixed(":e PATH", "open a path; :e alone browses"),
                fixed(":w NAME", "save the tab as a project"),
                fixed(":tabn :tabp", "next tab, previous tab"),
                fixed(":42 :$", "go to line 42, to the newest"),
                fixed(":noh", "clear the search"),
                fixed(":time 2h", "a time range"),
                fixed(":set notime", "hide a column; also level, file, fields"),
                fixed(":set wrap", "also utc, follow, ic; no turns off"),
                fixed(":keys", "change key bindings"),
                bound(&[act(Action::Commands)], "find any action by name"),
            ],
        ),
        (
            "Logs",
            vec![
                bound(
                    &[act(Action::Open)],
                    "open files, folders, servers or buckets",
                ),
                bound(
                    &[act(Action::NextTab), act(Action::PrevTab)],
                    "next tab, previous tab",
                ),
                bound(&[Command::GoTab], "next tab; 2 first: the second"),
                bound(
                    &[
                        act(Action::CloseTab),
                        act(Action::Save),
                        act(Action::Projects),
                    ],
                    "close tab, save as project, projects",
                ),
                bound(
                    &[act(Action::Reconnect), act(Action::Disconnect)],
                    "reconnect, disconnect",
                ),
                bound(
                    &[act(Action::LoadOlder), act(Action::LoadAll)],
                    "load older lines, load whole logs",
                ),
                bound(&[act(Action::Help)], "this help"),
                bound(&[act(Action::Keys)], "change these keys"),
                bound(&[act(Action::Quit)], "quit"),
            ],
        ),
    ]
}

fn help(keys: &Keymap, width: usize) -> Vec<Shown<'static>> {
    let table = help_table(keys);
    let widest = table
        .iter()
        .flat_map(|(_, rows)| rows)
        .filter_map(|row| row.0.as_deref())
        .map(UnicodeWidthStr::width)
        .max()
        .unwrap_or(0)
        .clamp(14, KEY_ROOM);
    let mut out = Vec::new();
    for (group, rows) in table {
        out.push(Shown::styled(group, bold()));
        for (key, what) in rows {
            if key.as_ref().is_some_and(String::is_empty) {
                continue;
            }
            out.push(Shown::from(vec![
                Span::styled(
                    format!("  {}  ", fit(key.as_deref().unwrap_or_default(), widest)),
                    accent(),
                ),
                Span::raw(fit_short(&what, width.saturating_sub(widest + 4))),
            ]));
        }
        out.push(Shown::default());
    }
    out.pop();
    out
}

fn help_popup(frame: &mut Frame, app: &mut App, area: Rect, top: &mut usize) {
    let lines = help(&app.keys, usize::from(area.width.saturating_sub(8)).min(70));
    let spot = centered(area, 74, lines.len() as u16 + 4);
    let inside = popup(frame, app, spot, "Keys and mouse", true);
    let room = usize::from(inside.height.saturating_sub(2));
    *top = (*top).min(lines.len().saturating_sub(room));
    let more = lines.len() > room;
    let shown: Vec<Shown> = lines.into_iter().skip(*top).take(room).collect();
    frame.render_widget(Paragraph::new(shown), inside);
    if inside.height >= 2 {
        let scroll = app.keys.together(&[Command::Down, Command::Up]);
        let note = if more && !scroll.is_empty() {
            format!("  Esc closes, the wheel or {scroll} scroll")
        } else {
            "  Esc closes".into()
        };
        let foot = row_at(inside, usize::from(inside.height) - 1);
        let held = app.choice.clone();
        let mut strip = Strip::new(foot, &mut app.hits, app.hover.as_ref()).holding(held.as_ref());
        strip.button("Change keys", false, Spot::Act(Action::Keys));
        strip.text(note, dim());
        strip.render(frame);
    }
}

fn detail_popup(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    line: &pulse_core::Line,
    top: &mut usize,
) {
    let width = area.width.saturating_sub(4).min(120);
    let about = side::about(app, line, usize::from(width.saturating_sub(4)), None);
    let spot = centered(area, width, about.rows.len() as u16 + 4);
    let inside = popup(frame, app, spot, "Line", true);
    if inside.height < 3 {
        return;
    }
    let body = Rect::new(inside.x, inside.y, inside.width, inside.height - 2);
    let chosen = app.choice.clone();
    *top = side::facts(frame, app, body, about, *top, chosen.as_ref());
    side::buttons(
        frame,
        app,
        row_at(inside, usize::from(inside.height) - 1),
        true,
        chosen,
    );
}

fn forget(frame: &mut Frame, app: &mut App, area: Rect, name: &str) {
    let question = format!("Delete the saved project {}?", clean(name));
    let spot = centered(area, (question.width() + 6).clamp(44, 80) as u16, 6);
    let inside = popup(frame, app, spot, "Delete", true);
    frame.render_widget(Shown::from(question), row_at(inside, 0));
    frame.render_widget(
        Shown::styled("The log files are not touched.", dim()),
        row_at(inside, 1),
    );
    let held = app.choice.clone();
    let mut strip =
        Strip::new(row_at(inside, 3), &mut app.hits, app.hover.as_ref()).holding(held.as_ref());
    strip.button("Delete (y)", false, Spot::Button(Button::Accept));
    strip.gap(1);
    strip.button("Keep it", false, Spot::Button(Button::Cancel));
    strip.render(frame);
}

pub fn modal(frame: &mut Frame, app: &mut App, shown: &mut Modal, area: Rect) {
    match shown {
        Modal::Menu { x, y, at, items } => menu(frame, app, area, *x, *y, *at, items),
        Modal::Palette { input, at } => palette(frame, app, area, input, *at),
        Modal::Time { at, input } => times(frame, app, area, *at, input),
        Modal::Browse(held) => browser(frame, app, area, held),
        Modal::Help { top } => help_popup(frame, app, area, top),
        Modal::Keys(held) => editor::draw(frame, app, area, held),
        Modal::Levels { at } => {
            let Some(tab) = app.tab() else {
                return;
            };
            let rows = level_rows(tab)
                .into_iter()
                .enumerate()
                .map(|(index, row)| {
                    let key = if row.label == "Other" { 0 } else { index + 1 };
                    let text = format!("{key}  {}  {:>10}", fit(&row.label, 8), grouped(row.count));
                    (!tab.hidden_levels.contains(&row.name), text)
                })
                .collect();
            let shown = Ticks {
                title: "Levels".into(),
                rows,
                at: *at,
                accept: None,
            };
            ticks(frame, app, area, shown);
        }
        Modal::Files { at } => {
            let Some(tab) = app.tab() else {
                return;
            };
            let names = file_names(app, tab);
            let files = file_rows(tab);
            let widest = files
                .iter()
                .filter_map(|file| names.get(&file.0))
                .map(|name| name.width())
                .max()
                .unwrap_or(0)
                .min(60);
            let rows = files
                .into_iter()
                .map(|(file, _, lines)| {
                    let name = names.get(&file).map_or("", String::as_str);
                    let text = format!("{}  {:>12}", fit(name, widest), counted(lines, "line"));
                    (!tab.hidden_files.contains(&file), text)
                })
                .collect();
            let shown = Ticks {
                title: "Files".into(),
                rows,
                at: *at,
                accept: None,
            };
            ticks(frame, app, area, shown);
        }
        Modal::Columns { at } => {
            let single = app.tab().is_some_and(|tab| file_names(app, tab).len() < 2);
            let rows = Column::ALL
                .into_iter()
                .enumerate()
                .map(|(index, column)| {
                    let mut text = format!("{}  {}", index + 1, column.name());
                    if column == Column::File && single {
                        text.push_str("  (shown with 2 or more files)");
                    }
                    (app.columns.shows(column), text)
                })
                .collect();
            let shown = Ticks {
                title: "Columns".into(),
                rows,
                at: *at,
                accept: None,
            };
            ticks(frame, app, area, shown);
        }
        Modal::Pick { choices, at, place } => {
            let widest = choices
                .iter()
                .map(|choice| choice.found.set.name.width())
                .max()
                .unwrap_or(0)
                .min(60);
            let rows = choices
                .iter()
                .map(|choice| {
                    let set = &choice.found.set;
                    let bytes = set.files.iter().map(|file| file.size).sum();
                    let mut text =
                        format!("{}  {:>9}", fit(&clean(&set.name), widest), size(bytes));
                    if set.files.len() > 1 {
                        text.push_str(&format!("  {} files", set.files.len()));
                    }
                    (choice.on, text)
                })
                .collect();
            let ticked = choices.iter().filter(|choice| choice.on).count();
            let title = format!("Pick logs in {}", fit_short(place, 60));
            let shown = Ticks {
                title,
                rows,
                at: *at,
                accept: Some(if ticked > 0 { "Open ticked" } else { "Open" }),
            };
            ticks(frame, app, area, shown);
        }
        Modal::Detail { line, top } => detail_popup(frame, app, area, line, top),
        Modal::Forget { name } => forget(frame, app, area, name),
        Modal::Prompt { .. } => {}
    }
}

pub fn field(frame: &mut Frame, area: Rect, lead: &str, input: &Input, hidden: bool, after: &str) {
    let lead_width = lead.width();
    let room = usize::from(area.width).saturating_sub(lead_width + after.width() + 1);
    let mask = |text: &str| "•".repeat(text.chars().count());
    let (text, before) = if hidden {
        (mask(input.text()), mask(input.before_cursor()))
    } else {
        (input.text().to_string(), input.before_cursor().to_string())
    };
    let visible_before = tail(&before, room);
    let skipped = before.width() - visible_before.width();
    let shown = cut(vec![Span::raw(text)], skipped, room);
    let used: usize = shown.iter().map(|span| span.content.width()).sum();
    let mut spans = vec![Span::styled(lead.to_string(), accent())];
    spans.extend(shown);
    spans.push(Span::raw(" ".repeat(room + 1 - used.min(room))));
    spans.push(Span::styled(after.to_string(), dim()));
    frame.render_widget(Shown::from(spans), area);
    let x = area.x + (lead_width + visible_before.width()) as u16;
    frame.set_cursor_position(Position::new(x.min(area.right().saturating_sub(1)), area.y));
}

pub fn prompt_line(frame: &mut Frame, area: Rect, kind: Prompt, input: &Input) {
    let (lead, after) = match kind {
        Prompt::Search {
            fresh: true,
            newer: false,
            ..
        } => (" ? ", ""),
        Prompt::Search { .. } => (" / ", ""),
        Prompt::SaveAs => (" save as: ", "Enter saves, Esc cancels "),
        Prompt::Command => (" :", "Enter runs, Tab completes "),
    };
    let after = if usize::from(area.width) < lead.width() + after.width() + 30 {
        ""
    } else {
        after
    };
    field(frame, area, lead, input, false, after);
}

pub fn question(frame: &mut Frame, app: &mut App, asked: &Question, area: Rect) {
    let width = area.width.saturating_sub(4).min(76);
    let room = usize::from(width.saturating_sub(4)).max(10);
    let (title, text, secret) = match asked {
        Question::TrustServer {
            server,
            key_type,
            fingerprint,
        } => (
            "New server",
            vec![
                format!("This is the first connection to {server}."),
                format!("Its {key_type} key fingerprint is"),
                fingerprint.clone(),
                "Trust it only if that matches what the server’s owner gave you.".into(),
            ],
            false,
        ),
        Question::Password { server, user } => (
            "Password",
            vec![format!("Password for {user} on {server}")],
            true,
        ),
        Question::Passphrase { key } => (
            "Passphrase",
            vec![format!("Passphrase for the key {}", key.display())],
            true,
        ),
        Question::SecretKey { bucket, id } if id.is_empty() => (
            "Account key",
            vec![format!("Account key for {bucket}")],
            true,
        ),
        Question::SecretKey { id, .. } => (
            "Secret key",
            vec![format!("Secret access key for {id}")],
            true,
        ),
    };
    let mut lines: Vec<Shown> = text
        .into_iter()
        .flat_map(|line| wrapped(vec![Span::raw(clean(&line).into_owned())], room))
        .map(Shown::from)
        .collect();
    let used = lines.len();
    if secret {
        lines.push(Shown::default());
        lines.push(Shown::default());
        lines.push(Shown::styled("It’s saved in your keychain.", dim()));
    }
    lines.push(Shown::default());
    let count = lines.len();
    let spot = centered(area, width, count as u16 + 3);
    let inside = popup(frame, app, spot, title, false);
    frame.render_widget(Paragraph::new(lines), inside);
    if secret && used + 1 < usize::from(inside.height) {
        field(frame, row_at(inside, used + 1), "› ", &app.secret, true, "");
    }
    if count < usize::from(inside.height) {
        let held = app.choice.clone();
        let mut strip = Strip::new(row_at(inside, count), &mut app.hits, app.hover.as_ref())
            .holding(held.as_ref());
        let (accept, cancel) = if secret {
            ("Sign in (Enter)", "Cancel (Esc)")
        } else {
            ("Trust it (y)", "Cancel (n)")
        };
        strip.button(accept, false, Spot::Button(Button::Accept));
        strip.gap(1);
        strip.button(cancel, false, Spot::Button(Button::Cancel));
        strip.render(frame);
    }
}
