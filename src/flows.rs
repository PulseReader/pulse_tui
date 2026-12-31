use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use pulse_core::{Ask, Clock, Place, Problem, ProblemKind, Server, Servers};
use pulse_engine::{Engine, Parts, WINDOW};
use pulse_sources::LocalFiles;
use ratatui::{
    Terminal,
    backend::TestBackend,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
};

use crate::{
    Unsaved,
    app::action::Action,
    app::open::{SignInChoice, Targets},
    app::tab::{Link, Tab},
    app::{App, Focus, Modal, Screen},
    input::hit::{Button, Spot},
    input::ring::{Stop, Zone},
    store::Store,
    ui,
};

struct NoServers;

impl Servers for NoServers {
    fn known(&self) -> Vec<Server> {
        Vec::new()
    }

    fn connect(&self, _: &Server, _: &dyn Ask) -> Result<Arc<dyn Place>, Problem> {
        Err(Problem::new(
            ProblemKind::Unreachable,
            "There are no servers in this test.",
            "",
        ))
    }
}

struct Rig {
    app: App,
    engine: Option<Engine>,
    terminal: Terminal<TestBackend>,
    folder: PathBuf,
}

const LINES: usize = 300;
const ERRORS: usize = 6;
const WARNINGS: usize = 24;
const JOBS: usize = 3;
const ALL: usize = LINES + JOBS;

fn line(number: usize) -> String {
    let time = format!("2026-12-28T10:{:02}:{:02}Z", number / 60, number % 60);
    if number % 50 == 7 {
        format!("{time} ERROR upstream timeout status=504 user={number}\n")
    } else if number % 12 == 5 {
        format!("{time} WARN slow query ms={number}\n")
    } else {
        format!("{time} INFO request served status=200 user={number}\n")
    }
}

impl Rig {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("pulse-tui-flows-{name}-{}", std::process::id()));
        let logs = folder.join("logs");
        fs::create_dir_all(&logs).unwrap();
        let api: String = (0..LINES).map(line).collect();
        fs::write(logs.join("api.log"), api).unwrap();
        let jobs: String = [
            ("10:02:00", "web"),
            ("10:02:30", "mail"),
            ("10:05:00", "mail"),
        ]
        .iter()
        .map(|(time, queue)| {
            format!("time=2026-12-28T{time}Z level=info msg=\"job done\" queue={queue}\n")
        })
        .collect();
        fs::write(logs.join("jobs.log"), jobs).unwrap();
        let (app, engine) = Self::start(&folder);
        let terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        let mut rig = Self {
            app,
            engine: Some(engine),
            terminal,
            folder,
        };
        rig.wait_for_logs();
        rig
    }

    fn start(folder: &Path) -> (App, Engine) {
        let files: Arc<dyn Place> = Arc::new(LocalFiles::new());
        let engine = Engine::start(Parts {
            this_computer: files.clone(),
            servers: Arc::new(NoServers),
            clouds: Arc::new(pulse_cloud::CloudClient::default()),
            formats: pulse_parsers::built_in(Clock::UTC),
            zone: Clock::UTC,
            keeper: Box::new(Unsaved),
            diagnostics: None,
            window: WINDOW,
        });
        let targets = Targets {
            known: Vec::new(),
            choice: SignInChoice {
                key: None,
                password: false,
            },
        };
        let link = Link(engine.commands.clone());
        let store = Store::new(Some(folder.join("data")));
        let mut app = App::new(link, files, targets, store, Clock::UTC, None);
        app.open_text(&folder.join("logs").to_string_lossy());
        (app, engine)
    }

    fn restart(&mut self) {
        if let Some(engine) = self.engine.take() {
            engine.stop(Duration::from_secs(2));
        }
        let (app, engine) = Self::start(&self.folder);
        self.app = app;
        self.engine = Some(engine);
        self.wait_for_logs();
    }

    fn wait_for_logs(&mut self) {
        self.wait("the logs to open", |app| {
            app.tab().is_some_and(|tab| tab.length == ALL)
        });
    }

    fn step(&mut self) {
        let engine = self.engine.as_ref().unwrap();
        while let Ok(update) = engine.updates.try_recv() {
            self.app.update(update);
        }
        self.app.tick();
    }

    fn wait(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            self.step();
            let drawn = self
                .app
                .tab()
                .is_none_or(|tab| tab.ready && tab.number == tab.drawn);
            if drawn && done(&self.app) {
                break;
            }
            assert!(Instant::now() < until, "gave up waiting for {what}");
            thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(5));
            self.step();
        }
    }

    fn tab(&self) -> &Tab {
        self.app.tab().unwrap()
    }

    fn screen(&mut self) -> Vec<String> {
        let app = &mut self.app;
        self.terminal.draw(|frame| ui::draw(frame, app)).unwrap();
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol().chars().next().unwrap_or(' '))
                    .collect()
            })
            .collect()
    }

    fn find(&mut self, text: &str) -> (u16, u16) {
        let screen = self.screen();
        for (y, row) in screen.iter().enumerate() {
            if let Some(byte) = row.find(text) {
                return (row[..byte].chars().count() as u16, y as u16);
            }
        }
        panic!("{text:?} isn’t on screen:\n{}", screen.join("\n"));
    }

    fn shows(&mut self, text: &str) -> bool {
        self.screen().iter().any(|row| row.contains(text))
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        self.screen();
        self.app.mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        });
        self.step();
    }

    fn click(&mut self, (x, y): (u16, u16)) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        self.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    }

    fn click_on(&mut self, text: &str) {
        let at = self.find(text);
        self.click(at);
    }

    fn click_spot(&mut self, spot: Spot) {
        self.screen();
        let area = self
            .app
            .hits
            .area(&spot)
            .unwrap_or_else(|| panic!("{spot:?} isn’t on screen"));
        self.click((area.x + area.width / 2, area.y));
    }

    fn right_click(&mut self, (x, y): (u16, u16)) {
        self.mouse(MouseEventKind::Down(MouseButton::Right), x, y);
    }

    fn right_click_spot(&mut self, spot: Spot) {
        self.screen();
        let area = self
            .app
            .hits
            .area(&spot)
            .unwrap_or_else(|| panic!("{spot:?} isn’t on screen"));
        self.right_click((area.x + area.width / 2, area.y));
    }

    fn key(&mut self, code: KeyCode) {
        self.screen();
        self.app.key(KeyEvent::new(code, KeyModifiers::NONE));
        self.step();
    }

    fn typed(&mut self, text: &str) {
        for letter in text.chars() {
            self.key(KeyCode::Char(letter));
        }
    }

    fn control(&mut self, letter: char) {
        self.press(KeyCode::Char(letter), KeyModifiers::CONTROL);
    }

    fn press(&mut self, code: KeyCode, held: KeyModifiers) {
        self.screen();
        self.app.key(KeyEvent::new(code, held));
        self.step();
    }

    fn held(&self) -> Option<Spot> {
        self.app.button.as_ref().map(|stop| stop.spot.clone())
    }

    fn tab_to(&mut self, zone: Zone, spot: Spot) {
        let wanted = Some(Stop { zone, spot });
        for _ in 0..60 {
            if self.app.button == wanted {
                return;
            }
            self.key(KeyCode::Tab);
        }
        panic!("Tab never reached {wanted:?}");
    }

    fn run(&mut self, command: &str) {
        self.key(KeyCode::Char(':'));
        self.typed(command);
        self.key(KeyCode::Enter);
    }

    fn rows(&mut self) -> Vec<usize> {
        self.screen();
        self.app
            .hits
            .iter()
            .filter_map(|(_, spot)| match spot {
                Spot::Row(row) => Some(*row),
                _ => None,
            })
            .collect()
    }

    fn newest(&mut self) -> String {
        let screen = self.screen();
        let area = self.app.hits.area(&Spot::LogPanel).unwrap();
        screen[usize::from(area.y)..usize::from(area.bottom())]
            .iter()
            .map(|row| {
                row.chars()
                    .skip(area.x.into())
                    .take(area.width.into())
                    .collect()
            })
            .rfind(|row: &String| row.contains("job done"))
            .unwrap()
    }

    fn settle(&mut self, what: &str, cursor: usize) {
        self.wait(what, move |app| {
            app.tab()
                .is_some_and(|tab| tab.cursor == cursor && !tab.seeking)
        });
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.take() {
            engine.stop(Duration::from_secs(2));
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn clicking_a_line_shows_it_and_its_menu_filters() {
    let mut rig = Rig::new("lines");
    assert!(rig.shows("Levels") && rig.shows("Files") && rig.shows("Details"));
    let at = rig.find("slow query ms=293");
    rig.click(at);
    assert!(rig.shows("message"));
    assert_eq!(rig.tab().cursor, rig.tab().length - 8);
    assert!(!rig.tab().follow);
    rig.right_click(at);
    assert!(rig.shows("Actions") && rig.shows("Show only Warn lines"));
    rig.click_on("Show only Warn lines");
    rig.wait("only warnings", |app| {
        app.tab().is_some_and(|tab| tab.length == WARNINGS)
    });
    assert!(rig.app.modal.is_none());
    rig.click_on("levels hidden ×");
    rig.wait("every level", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL)
    });
}

#[test]
fn the_side_panels_hide_and_show() {
    let mut rig = Rig::new("panels");
    rig.click_spot(Spot::Level("Info".into()));
    rig.wait("Info to hide", |app| {
        app.tab().is_some_and(|tab| tab.length == ERRORS + WARNINGS)
    });
    assert!(rig.shows("[ ] Info"));
    rig.click_spot(Spot::Level("Info".into()));
    rig.wait("Info to return", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL)
    });
    rig.click_on("[x] jobs.log");
    rig.wait("a file to hide", |app| {
        app.tab().is_some_and(|tab| tab.length == LINES)
    });
    rig.key(KeyCode::Char('a'));
    rig.wait("the file to return", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL)
    });
    rig.click_spot(Spot::Act(Action::Details));
    assert!(!rig.app.details && !rig.shows("as written") && !rig.shows("message"));
    rig.click_on("[Details]");
    assert!(rig.app.details);
}

#[test]
fn the_search_box_searches_as_you_type() {
    let mut rig = Rig::new("search");
    rig.click_spot(Spot::SearchBox);
    rig.typed("timeout");
    rig.wait("matches", |app| {
        app.tab().is_some_and(|tab| tab.search.text == "timeout")
    });
    assert!(rig.shows("6 matches"));
    rig.key(KeyCode::Enter);
    assert!(rig.app.modal.is_none());
    rig.click_on("Only matches");
    rig.wait("only matches", |app| {
        app.tab().is_some_and(|tab| tab.length == ERRORS)
    });
    rig.click_on("only matches ×");
    rig.wait("every line", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL)
    });
    rig.click_spot(Spot::Act(Action::ClearSearch));
    rig.wait("the search to clear", |app| {
        app.tab().is_some_and(|tab| tab.search.text.is_empty())
    });
    rig.key(KeyCode::Char('/'));
    rig.typed("slow");
    rig.key(KeyCode::Esc);
    rig.wait("the old search", |app| {
        app.tab().is_some_and(|tab| tab.search.text.is_empty())
    });
}

#[test]
fn a_field_in_the_details_filters_on_click() {
    let mut rig = Rig::new("fields");
    rig.click_on("job done  queue=mail");
    rig.click_on("queue  mail");
    rig.wait("the filter", |app| {
        app.tab().is_some_and(|tab| tab.length == 2)
    });
    assert_eq!(rig.tab().search.text, "queue=mail");
}

#[test]
fn a_time_range_can_be_picked_typed_or_dragged() {
    let mut rig = Rig::new("time");
    rig.click_on("[Time: all ▾]");
    assert!(rig.shows("Last 15 minutes"));
    rig.typed("10:01 to 10:02");
    rig.key(KeyCode::Enter);
    rig.wait("a minute of lines", |app| {
        app.tab().is_some_and(|tab| !tab.range_label.is_empty())
    });
    assert_eq!(rig.tab().length, 122);
    rig.click_on("10:01 to 10:02 ×");
    rig.wait("every line", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL)
    });
    rig.screen();
    let chart = rig.app.hits.area(&Spot::Timeline).unwrap();
    let (left, right) = (chart.x + chart.width / 4, chart.x + chart.width / 2);
    rig.mouse(MouseEventKind::Down(MouseButton::Left), left, chart.y);
    rig.mouse(MouseEventKind::Drag(MouseButton::Left), right, chart.y);
    assert!(rig.shows("release to show only this"));
    rig.mouse(MouseEventKind::Up(MouseButton::Left), right, chart.y);
    rig.wait("the dragged range", |app| {
        app.tab()
            .is_some_and(|tab| !tab.range_label.is_empty() && tab.length < LINES / 2)
    });
    assert!(rig.tab().length > LINES / 8);
    rig.key(KeyCode::Esc);
    rig.click_spot(Spot::Timeline);
    rig.wait("a jump", |app| app.tab().is_some_and(|tab| !tab.follow));
}

#[test]
fn commands_help_and_the_folder_browser_open() {
    let mut rig = Rig::new("commands");
    rig.click_on("[Commands]");
    rig.typed("utc");
    assert!(rig.shows("Local time or UTC"));
    rig.click_on("Local time or UTC");
    assert!(rig.app.modal.is_none());
    rig.click_on("[?]");
    assert!(rig.shows("Keys and mouse"));
    rig.click_spot(Spot::Button(crate::input::hit::Button::Close));
    assert!(rig.app.modal.is_none());
    rig.click_on("[Open]");
    assert!(matches!(rig.app.modal, Some(Modal::Browse(_))));
    rig.click_on("[ ] jobs.log");
    rig.click_on("Open 1");
    rig.wait("a second tab", |app| {
        app.tabs.len() == 2 && app.tab().is_some_and(|tab| tab.length == JOBS)
    });
    rig.click_spot(Spot::Tab(0));
    assert_eq!(rig.app.current, 0);
    rig.click_spot(Spot::CloseTab(1));
    assert_eq!(rig.app.tabs.len(), 1);
    rig.click_spot(Spot::CloseTab(0));
    assert!(rig.app.screen == Screen::Home);
}

#[test]
fn right_click_menus_work_on_levels_files_tabs_and_the_timeline() {
    let mut rig = Rig::new("menus");
    rig.right_click_spot(Spot::Level("Warn".into()));
    rig.click_on("Hide Warn lines");
    rig.wait("warnings to hide", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL - WARNINGS)
    });
    rig.right_click_spot(Spot::Level("Warn".into()));
    rig.click_on("Show all levels");
    rig.wait("every level", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL)
    });
    let at = rig.find("[x] jobs.log");
    rig.right_click(at);
    rig.click_on("Show only jobs.log");
    rig.wait("one file", |app| {
        app.tab().is_some_and(|tab| tab.length == JOBS)
    });
    let at = rig.find("jobs.log");
    rig.right_click(at);
    rig.screen();
    rig.right_click_spot(Spot::Tab(0));
    assert!(rig.shows("Load whole logs") && rig.shows("Close this tab"));
    rig.key(KeyCode::Esc);
    assert!(rig.app.modal.is_none());
    rig.key(KeyCode::Char('f'));
    rig.key(KeyCode::Char('a'));
    rig.wait("both files", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL)
    });
    rig.screen();
    let chart = rig.app.hits.area(&Spot::Timeline).unwrap();
    rig.right_click((chart.x + chart.width / 2, chart.y));
    rig.click_on("Show up to");
    rig.wait("an end time", |app| {
        app.tab()
            .is_some_and(|tab| !tab.range_label.is_empty() && tab.length < ALL)
    });
}

#[test]
fn dragging_selects_lines_and_the_wheel_and_scrollbar_scroll() {
    let mut rig = Rig::new("drag");
    let (from, to) = (rig.find("user=298"), rig.find("user=295"));
    rig.mouse(MouseEventKind::Down(MouseButton::Left), from.0, from.1);
    rig.mouse(MouseEventKind::Drag(MouseButton::Left), to.0, to.1);
    rig.mouse(MouseEventKind::Up(MouseButton::Left), to.0, to.1);
    let (first, last) = rig.tab().selected().unwrap();
    assert!(rig.tab().anchor.is_some() && rig.shows("lines selected"));
    assert_eq!(last.at - first.at, 3000, "{first:?} {last:?}");
    rig.key(KeyCode::Esc);
    assert!(rig.tab().anchor.is_none());
    let before = rig.tab().cursor;
    rig.mouse(MouseEventKind::ScrollUp, from.0, from.1);
    assert_eq!(rig.tab().cursor, before - 3);
    let levels = rig.find("[x] Info");
    rig.mouse(MouseEventKind::ScrollDown, levels.0, levels.1);
    assert_eq!(rig.tab().cursor, before - 3);
    rig.screen();
    let bar = rig.app.hits.area(&Spot::Scrollbar).unwrap();
    rig.click((bar.x, bar.y + 1));
    rig.wait("the top", |app| {
        app.tab().is_some_and(|tab| tab.cursor < 30)
    });
}

#[test]
fn a_saved_project_opens_and_is_forgotten_from_the_start_screen() {
    let mut rig = Rig::new("saved");
    rig.key(KeyCode::Char('S'));
    rig.key(KeyCode::Enter);
    rig.click_spot(Spot::CloseTab(0));
    assert!(rig.app.screen == Screen::Home);
    assert_eq!(rig.app.home.saved.len(), 1);
    rig.click_spot(Spot::Saved(0));
    rig.click_spot(Spot::Saved(0));
    rig.wait("the project to open", |app| {
        app.tabs.len() == 1 && app.tab().is_some_and(|tab| tab.length == ALL)
    });
    rig.key(KeyCode::Char('p'));
    assert!(rig.app.screen == Screen::Home);
    rig.click_spot(Spot::DeleteSaved(0));
    assert!(matches!(rig.app.modal, Some(Modal::Forget { .. })));
    rig.click_spot(Spot::Button(crate::input::hit::Button::Accept));
    assert!(rig.app.home.saved.is_empty());
}

#[test]
fn tab_walks_every_panel_and_button_and_back() {
    let mut rig = Rig::new("tab");
    for panel in [Focus::Levels, Focus::Files, Focus::Details] {
        rig.key(KeyCode::Tab);
        assert!(rig.app.focus == panel && rig.app.button.is_none());
    }
    let mut stops = Vec::new();
    loop {
        rig.key(KeyCode::Tab);
        let Some(stop) = rig.app.button.clone() else {
            break;
        };
        assert!(!stops.contains(&stop), "{stop:?} twice in {stops:?}");
        stops.push(stop);
    }
    assert!(rig.app.focus == Focus::Logs);
    let seen: Vec<Spot> = stops.into_iter().map(|stop| stop.spot).collect();
    for wanted in [
        Spot::Act(Action::Copy),
        Spot::Tab(0),
        Spot::CloseTab(0),
        Spot::Act(Action::Open),
        Spot::Act(Action::Utc),
        Spot::SearchBox,
        Spot::Act(Action::Time),
        Spot::Act(Action::Commands),
        Spot::Timeline,
    ] {
        assert!(
            seen.contains(&wanted),
            "{wanted:?} is missing from {seen:?}"
        );
    }
    rig.key(KeyCode::BackTab);
    assert_eq!(rig.held().as_ref(), seen.last());
    rig.key(KeyCode::Esc);
    assert!(rig.held().is_none());
}

#[test]
fn enter_presses_the_button_in_focus() {
    let mut rig = Rig::new("press");
    rig.tab_to(Zone::Tools, Spot::Act(Action::Follow));
    assert!(rig.tab().follow);
    rig.key(KeyCode::Enter);
    assert!(!rig.tab().follow);
    assert_eq!(rig.held(), Some(Spot::Act(Action::Follow)));
    rig.key(KeyCode::Char(' '));
    assert!(rig.tab().follow);
    rig.key(KeyCode::Char('l'));
    assert_eq!(rig.held(), Some(Spot::Act(Action::Columns)));
    rig.key(KeyCode::Char('h'));
    assert_eq!(rig.held(), Some(Spot::Act(Action::Follow)));
    rig.tab_to(Zone::Tools, Spot::Act(Action::Time));
    rig.key(KeyCode::Enter);
    assert!(matches!(rig.app.modal, Some(Modal::Time { .. })));
    rig.key(KeyCode::Esc);
    assert_eq!(rig.held(), Some(Spot::Act(Action::Time)));
    rig.key(KeyCode::Char('j'));
    assert!(rig.held().is_none() && !rig.tab().follow || rig.tab().follow);
    rig.tab_to(Zone::Tools, Spot::SearchBox);
    rig.key(KeyCode::Enter);
    assert!(rig.app.typing_search());
    rig.typed("timeout");
    rig.key(KeyCode::Tab);
    assert!(rig.app.modal.is_none() && rig.held().is_some());
    rig.wait("the search", |app| {
        app.tab().is_some_and(|tab| tab.search.text == "timeout")
    });
    rig.tab_to(Zone::Header, Spot::CloseTab(0));
    rig.key(KeyCode::Enter);
    assert!(rig.app.screen == Screen::Home);
}

#[test]
fn the_timeline_is_worked_from_the_keyboard() {
    let mut rig = Rig::new("chart");
    rig.tab_to(Zone::Chart, Spot::Timeline);
    assert!(rig.shows("Enter goes there"));
    rig.typed("0");
    rig.key(KeyCode::Enter);
    rig.wait("a jump to the start", |app| {
        app.tab().is_some_and(|tab| tab.cursor < 10 && !tab.follow)
    });
    assert!(rig.held().is_none() && rig.app.focus == Focus::Logs);
    rig.tab_to(Zone::Chart, Spot::Timeline);
    rig.typed("0v40l");
    assert!(rig.shows("Enter to show only this"));
    rig.key(KeyCode::Enter);
    rig.wait("a range", |app| {
        app.tab()
            .is_some_and(|tab| !tab.range_label.is_empty() && tab.length < ALL / 2)
    });
}

#[test]
fn vim_keys_move_with_counts_and_jumps() {
    let mut rig = Rig::new("motions");
    rig.typed("gg");
    rig.settle("the first line", 0);
    rig.typed("5j");
    rig.settle("five down", 5);
    rig.typed("2k");
    rig.settle("two up", 3);
    rig.typed("12G");
    rig.settle("line 12", 11);
    rig.typed("3gg");
    rig.settle("line 3", 2);
    rig.typed("50%");
    rig.settle("halfway", ALL / 2 - 1);
    let visible = rig.rows();
    let (first, last) = (visible[0], *visible.last().unwrap());
    rig.typed("H");
    rig.settle("the top of the screen", first);
    rig.typed("L");
    rig.settle("the bottom of the screen", last);
    rig.typed("M");
    rig.settle("the middle of the screen", first + (last - first) / 2);
    let middle = rig.tab().cursor;
    rig.typed("zt");
    assert_eq!(rig.rows()[0], middle);
    rig.typed("zb");
    assert_eq!(rig.rows().last(), Some(&middle));
    rig.typed("zz");
    let visible = rig.rows();
    assert!(visible[0] < middle && *visible.last().unwrap() > middle);
    rig.control('d');
    assert!(rig.tab().cursor > middle + 5);
    rig.control('u');
    assert_eq!(rig.tab().cursor, middle);
    let top = rig.rows()[0];
    rig.control('e');
    assert_eq!((rig.rows()[0], rig.tab().cursor), (top + 1, middle));
    rig.control('y');
    assert_eq!(rig.rows()[0], top);
    rig.typed("G");
    rig.wait("the newest line", |app| {
        app.tab()
            .is_some_and(|tab| tab.follow && tab.cursor == ALL - 1)
    });
    rig.typed("$");
    rig.screen();
    rig.typed("0");
    assert_eq!(rig.app.shift, 0);
}

#[test]
fn slash_searches_newer_and_question_mark_older() {
    let mut rig = Rig::new("direction");
    let at = |number: usize| {
        let line = 50 * number + 7;
        line + if line > 150 { 2 } else { 0 }
    };
    rig.typed("gg");
    rig.settle("the first line", 0);
    rig.typed("/timeout");
    rig.key(KeyCode::Enter);
    rig.settle("the first match", at(0));
    rig.typed("n");
    rig.settle("the next", at(1));
    rig.typed("n");
    rig.settle("and the next", at(2));
    rig.typed("N");
    rig.settle("back one", at(1));
    rig.typed("2n");
    rig.settle("two on", at(3));
    rig.typed("?timeout");
    rig.key(KeyCode::Enter);
    rig.settle("the one before", at(2));
    rig.typed("n");
    rig.settle("older again", at(1));
    rig.typed("N");
    rig.settle("newer", at(2));
    rig.typed("/");
    rig.key(KeyCode::Enter);
    rig.settle("the last search again", at(3));
    rig.typed("3n");
    rig.wait("the search to go round", |app| {
        app.tab()
            .is_some_and(|tab| !tab.seeking && tab.cursor == at(0))
    });
    assert!(rig.shows("went on from the oldest"));
}

#[test]
fn yank_copies_one_line_or_a_count_of_them() {
    let mut rig = Rig::new("yank");
    rig.typed("gg");
    rig.settle("the first line", 0);
    rig.typed("yy");
    rig.wait("one line", |app| {
        app.notice
            .as_ref()
            .is_some_and(|told| told.text.starts_with("Copied 1 line"))
    });
    rig.typed("3yy");
    rig.wait("three lines", |app| {
        app.notice
            .as_ref()
            .is_some_and(|told| told.text.starts_with("Copied 3 lines"))
    });
    assert!(rig.tab().anchor.is_none());
    assert_eq!(rig.tab().cursor, 0);
    rig.typed("2Y");
    rig.wait("two lines as written", |app| {
        app.notice
            .as_ref()
            .is_some_and(|told| told.text.starts_with("Copied 2 lines"))
    });
    rig.typed("v2j");
    assert!(rig.shows("lines selected"));
    rig.typed("y");
    rig.wait("the selection", |app| {
        app.tab().is_some_and(|tab| tab.anchor.is_none())
    });
}

#[test]
fn the_command_line_runs_commands() {
    let mut rig = Rig::new("colon");
    rig.run("42");
    rig.settle("line 42", 41);
    rig.run("set nowrap");
    assert!(!rig.app.wrap);
    rig.run("set wrap");
    assert!(rig.app.wrap);
    rig.run("levels");
    assert!(rig.app.focus == Focus::Levels);
    rig.typed("g4");
    rig.wait("Info to hide", |app| {
        app.tab().is_some_and(|tab| tab.length == ERRORS + WARNINGS)
    });
    rig.typed("4");
    rig.wait("Info to return", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL)
    });
    rig.run("time 10:01 to 10:02");
    rig.wait("a minute", |app| {
        app.tab().is_some_and(|tab| tab.length == 122)
    });
    rig.run("time all");
    rig.wait("every line", |app| {
        app.tab().is_some_and(|tab| tab.length == ALL)
    });
    rig.key(KeyCode::Char(':'));
    rig.typed("se");
    rig.key(KeyCode::Tab);
    assert!(rig.shows(":set "));
    rig.key(KeyCode::Backspace);
    rig.key(KeyCode::Backspace);
    rig.key(KeyCode::Backspace);
    rig.key(KeyCode::Backspace);
    assert!(rig.app.modal.is_some());
    rig.key(KeyCode::Backspace);
    assert!(rig.app.modal.is_none());
    rig.run("w kept");
    assert!(rig.shows("kept"));
    rig.run("nonsense");
    assert!(rig.shows("isn’t a command"));
    rig.run("help");
    assert!(rig.shows("Keys and mouse"));
    rig.typed("q");
    rig.run("q");
    assert!(rig.app.quit);
}

#[test]
fn popup_buttons_are_reached_with_tab() {
    let mut rig = Rig::new("popup");
    rig.key(KeyCode::Char('S'));
    rig.key(KeyCode::Enter);
    rig.key(KeyCode::Char('p'));
    assert!(rig.app.screen == Screen::Home);
    assert_eq!(rig.app.home.saved.len(), 1);
    rig.tab_to(Zone::Saved, Spot::DeleteSaved(0));
    rig.key(KeyCode::Enter);
    assert!(matches!(rig.app.modal, Some(Modal::Forget { .. })));
    rig.key(KeyCode::Tab);
    assert_eq!(rig.app.choice, Some(Spot::Button(Button::Accept)));
    rig.key(KeyCode::Tab);
    assert_eq!(rig.app.choice, Some(Spot::Button(Button::Cancel)));
    rig.key(KeyCode::Char('h'));
    rig.key(KeyCode::Enter);
    assert!(rig.app.modal.is_none() && rig.app.home.saved.is_empty());
}

#[test]
fn columns_hide_and_show() {
    let mut rig = Rig::new("columns");
    let all = rig.newest();
    for part in ["10:05:00", "Info", "jobs.log", "queue=mail"] {
        assert!(all.contains(part), "{part} is missing from {all}");
    }
    rig.typed("gc");
    assert!(matches!(rig.app.modal, Some(Modal::Columns { .. })));
    rig.typed("1jj ");
    rig.key(KeyCode::Esc);
    let shown = rig.newest();
    assert!(
        !shown.contains("10:05:00") && !shown.contains("jobs.log"),
        "{shown}"
    );
    assert!(
        shown.contains("Info") && shown.contains("queue=mail"),
        "{shown}"
    );
    assert!(rig.shows("2 columns hidden ×"));
    rig.run("set nolevel");
    rig.typed("x");
    let bare = rig.newest();
    assert!(!bare.contains("Info") && !bare.contains("queue="), "{bare}");
    assert!(bare.starts_with("│job done "), "{bare}");
    rig.click_on("4 columns hidden ×");
    assert_eq!(rig.newest(), all);
    rig.tab_to(Zone::Tools, Spot::Act(Action::Columns));
    rig.key(KeyCode::Enter);
    rig.click_on("2  Level");
    assert!(!rig.newest().contains("Info"));
    rig.typed("a");
    assert_eq!(rig.newest(), all);
    rig.typed("q");
    rig.run("set notime");
    assert!(!rig.newest().contains("10:05:00"));
    rig.run("set time");
    assert_eq!(rig.newest(), all);
}

#[test]
fn hidden_columns_come_back_the_next_time() {
    let mut rig = Rig::new("kept-columns");
    let all = rig.newest();
    rig.run("set notime");
    rig.run("set nofields");
    let left = rig.newest();
    assert_ne!(left, all);
    rig.restart();
    assert_eq!(rig.newest(), left);
    assert!(rig.shows("2 columns hidden ×"));
    rig.click_on("2 columns hidden ×");
    rig.restart();
    assert_eq!(rig.newest(), all);
}

#[test]
fn the_right_click_key_acts_on_whatever_has_focus() {
    let mut rig = Rig::new("right-key");
    for (code, held) in [
        (KeyCode::Char('.'), KeyModifiers::NONE),
        (KeyCode::F(10), KeyModifiers::SHIFT),
        (KeyCode::Menu, KeyModifiers::NONE),
        (KeyCode::F(14), KeyModifiers::NONE),
    ] {
        rig.press(code, held);
        assert!(rig.shows("Open the whole line"), "{code:?}");
        rig.key(KeyCode::Esc);
        assert!(rig.app.modal.is_none());
    }
    rig.typed("gl");
    rig.typed(".");
    assert!(rig.shows("Show all levels"));
    rig.typed(".");
    assert!(rig.app.modal.is_none());
    rig.key(KeyCode::Esc);
    rig.typed("f.");
    assert!(rig.shows("Show all files"));
    rig.key(KeyCode::Esc);
    rig.key(KeyCode::Esc);
    rig.tab_to(Zone::Header, Spot::Tab(0));
    rig.typed(".");
    assert!(rig.shows("Load whole logs") && rig.shows("Close this tab"));
    rig.key(KeyCode::Esc);
    rig.tab_to(Zone::Chart, Spot::Timeline);
    rig.typed(".");
    assert!(rig.shows("Show up to"));
}

#[test]
fn keys_are_changed_in_the_app_and_kept() {
    let mut rig = Rig::new("editor");
    let file = rig.folder.join("data/keybindings.toml");
    rig.app.use_keys(Some(file.clone()));
    let saved = |file: &PathBuf| fs::read_to_string(file).unwrap_or_default();
    rig.typed("gk");
    assert!(matches!(rig.app.modal, Some(Modal::Keys(_))));
    assert!(rig.shows("Key bindings") && rig.shows("Down one line"));
    rig.key(KeyCode::Enter);
    rig.typed("z");
    rig.key(KeyCode::Enter);
    assert!(rig.shows("z can’t be used"));
    assert_eq!(saved(&file), "");
    rig.key(KeyCode::Enter);
    rig.typed("n");
    rig.key(KeyCode::Enter);
    assert!(rig.shows("n now does “Down one line” instead of “Next match"));
    assert!(saved(&file).contains("down = [\"n\"]"));
    assert!(saved(&file).contains("next-match = []"));
    rig.typed("a");
    rig.control('n');
    rig.typed("q");
    rig.key(KeyCode::Enter);
    assert!(saved(&file).contains("down = [\"n\", \"Ctrl-n q\"]"));
    rig.typed("x");
    assert!(saved(&file).contains("down = [\"n\"]"));
    rig.key(KeyCode::Esc);
    assert!(rig.app.modal.is_none());
    rig.typed("gg");
    rig.settle("the first line", 0);
    rig.typed("nnn");
    rig.settle("three down", 3);
    rig.typed("j");
    rig.settle("j is free", 3);
    rig.key(KeyCode::Down);
    rig.settle("the arrows still move", 4);
    rig.typed("g?");
    assert!(rig.shows("n k "));
    rig.click_on("[Change keys]");
    assert!(matches!(rig.app.modal, Some(Modal::Keys(_))));
    rig.typed("r");
    assert!(saved(&file).contains("next-match = []"));
    assert!(!saved(&file).contains("down ="));
    rig.typed("R");
    assert!(rig.shows("again to put every key back"));
    rig.typed("R");
    assert_eq!(saved(&file).trim(), "");
    rig.key(KeyCode::Esc);
    rig.typed("j");
    rig.settle("j moves again", 5);
}

#[test]
fn editor_buttons_work_with_the_mouse() {
    let mut rig = Rig::new("editor-mouse");
    rig.app
        .use_keys(Some(rig.folder.join("data/keybindings.toml")));
    rig.run("keys");
    rig.click_on("Up one line");
    rig.click_spot(Spot::Button(Button::Add));
    rig.typed("w");
    rig.click_spot(Spot::Button(Button::Cancel));
    assert!(matches!(&rig.app.modal, Some(Modal::Keys(editor)) if editor.capture.is_none()));
    rig.click_spot(Spot::Button(Button::Change));
    rig.mouse(MouseEventKind::ScrollDown, 80, 20);
    rig.typed("K");
    rig.click_spot(Spot::Button(Button::Save));
    assert!(rig.shows("K now does “Up one line”."));
    rig.click_spot(Spot::Button(Button::Close));
    assert!(rig.app.modal.is_none());
    rig.typed("G");
    rig.wait("the newest line", |app| {
        app.tab().is_some_and(|tab| tab.cursor == ALL - 1)
    });
    rig.typed("K");
    rig.settle("one up", ALL - 2);
}

#[test]
fn a_keys_file_sets_the_keys_and_reports_mistakes() {
    let mut rig = Rig::new("keys-file");
    let file = rig.folder.join("data/keybindings.toml");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "right-click = [\"o\"]\nfly = \"f\"\n").unwrap();
    rig.app.use_keys(Some(file.clone()));
    assert!(rig.shows("keybindings.toml, line 2: there’s no command called fly."));
    rig.typed("o");
    assert!(rig.shows("Open the whole line"));
    rig.key(KeyCode::Esc);
    rig.typed("g");
    assert!(rig.shows("g…  g first line"));
    rig.key(KeyCode::Esc);
    fs::write(&file, "down = \"w\"\n").unwrap();
    rig.typed("gk");
    rig.key(KeyCode::Esc);
    rig.typed("ggww");
    rig.settle("two down", 2);
}
