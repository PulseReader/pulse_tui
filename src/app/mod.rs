pub mod act;
pub mod action;
pub mod browse;
pub mod clipboard;
pub mod command;
pub mod open;
pub mod tab;
pub mod time;

use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use pulse_core::{
    Answer, Bucket, Change, Clock, EVERY_FILE, FileId, FileSet, LevelSet, Line, LineId, Load,
    Location, MatchCount, Millis, OTHER_LEVEL, Place, Problem, ProjectId, Question, Row, Secret,
    Server, SessionId, Status, Workspace,
};
use pulse_engine::{Command, Goto, Update};
use ratatui::crossterm::event::Event as Terminal;

use crate::{
    app::action::Action,
    app::browse::Browser,
    app::open::{Found, MOST_TOGETHER, Origin, Targets, Want},
    app::tab::{Around, Link, MARGINS, Search, Tab},
    input::Input,
    input::hit::{Hits, Spot},
    input::keymap::{self, Binding, Chord, Keymap},
    input::ring::Stop,
    store::{Saved, SavedSource, Store},
    ui::editor::Editor,
    ui::rows::{Column, Columns},
    ui::text,
};

const NOTICE: Duration = Duration::from_secs(8);

pub enum Event {
    Input(Terminal),
    Engine(Box<Update>),
    Told(Problem),
    Stop,
}

pub struct LevelRow {
    pub name: String,
    pub label: String,
    pub count: usize,
}

pub fn level_rows(tab: &Tab) -> Vec<LevelRow> {
    let row = |name: &str, count| LevelRow {
        name: name.into(),
        label: name.into(),
        count,
    };
    let mut rows: Vec<LevelRow> = if tab.counts.levels.is_empty() {
        let levels = LevelSet::default();
        levels
            .iter()
            .rev()
            .map(|level| row(&level.name, 0))
            .collect()
    } else {
        let levels = tab.counts.levels.iter();
        levels
            .map(|(level, count)| row(&level.name, *count))
            .collect()
    };
    rows.push(LevelRow {
        name: OTHER_LEVEL.into(),
        label: "Other".into(),
        count: tab.counts.other,
    });
    rows
}

pub fn file_rows(tab: &Tab) -> Vec<(FileId, &str, usize)> {
    tab.overview
        .sources
        .iter()
        .flat_map(|source| &source.files)
        .map(|file| (file.file, file.name.as_str(), file.lines))
        .collect()
}

pub struct Notice {
    pub text: String,
    pub bad: bool,
    until: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Logs,
}

pub struct Home {
    pub input: Input,
    pub saved: Vec<Saved>,
    pub at: usize,
    pub typing: bool,
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub found: Found,
    pub load: Load,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    Search {
        regex: bool,
        match_case: bool,
        newer: bool,
        fresh: bool,
    },
    SaveAs,
    Command,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Logs,
    Levels,
    Files,
    Details,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drag {
    Rows,
    Bar,
    Time { from: u16, to: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    pub x: u16,
    pub width: u16,
    pub start: Millis,
    pub end: Millis,
}

impl Scale {
    pub fn step(&self) -> f64 {
        (self.end - self.start).max(1) as f64 / f64::from(self.width.max(1))
    }

    pub fn column(&self, x: u16) -> usize {
        usize::from(x.clamp(self.x, self.x + self.width.saturating_sub(1)) - self.x)
    }

    pub fn column_of(&self, at: Millis) -> usize {
        let column = ((at - self.start).max(0) as f64 / self.step()) as usize;
        column.min(usize::from(self.width).saturating_sub(1))
    }

    pub fn at(&self, x: u16) -> Millis {
        self.start + (self.column(x) as f64 * self.step()) as Millis
    }

    pub fn until(&self, x: u16) -> Millis {
        let next = (self.column(x) + 1) as f64 * self.step();
        (self.start + next as Millis - 1).min(self.end)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Run(Action),
    Popup,
    OnlyLevel(String),
    ToggleLevel(String),
    OnlyFile(FileId),
    ToggleFile(FileId),
    Field(String, String),
    CopyValue(String),
    Jump(Millis),
    Since(Millis),
    Until(Millis),
}

#[derive(Clone, Debug)]
pub struct MenuItem {
    pub label: String,
    pub key: String,
    pub chord: Option<Chord>,
    pub item: Item,
}

pub enum Modal {
    Menu {
        x: u16,
        y: u16,
        at: usize,
        items: Vec<MenuItem>,
    },
    Palette {
        input: Input,
        at: usize,
    },
    Time {
        at: usize,
        input: Input,
    },
    Browse(Box<Browser>),
    Help {
        top: usize,
    },
    Keys(Editor),
    Levels {
        at: usize,
    },
    Files {
        at: usize,
    },
    Columns {
        at: usize,
    },
    Pick {
        choices: Vec<Choice>,
        at: usize,
        place: String,
    },
    Detail {
        line: Arc<Line>,
        top: usize,
    },
    Prompt {
        kind: Prompt,
        input: Input,
    },
    Forget {
        name: String,
    },
}

pub struct Request {
    pub wants: VecDeque<(Want, Option<Load>)>,
    pub title: Option<String>,
    pub save: Option<String>,
}

impl Request {
    pub fn of(wants: Vec<Want>) -> Self {
        Self {
            wants: wants.into_iter().map(|want| (want, None)).collect(),
            title: None,
            save: None,
        }
    }

    pub fn saved(saved: &Saved, targets: &Targets) -> Result<Self, String> {
        let wants = saved
            .sources
            .iter()
            .map(|source| {
                let unknown = |kind: &str, name: &str| {
                    format!("{} uses the {kind} {name}, which isn’t known.", saved.name)
                };
                let origin = match &source.location {
                    Location::ThisComputer => Origin::Computer,
                    Location::Server(name) => {
                        let held = saved.servers.iter().chain(&targets.known);
                        let server = held.into_iter().find(|server| &server.name == name);
                        let server = server.cloned().ok_or_else(|| unknown("server", name))?;
                        Origin::Server(targets.signed(server))
                    }
                    Location::Cloud(name) => Origin::Cloud(
                        saved
                            .buckets
                            .iter()
                            .find(|bucket| &bucket.name == name)
                            .cloned()
                            .ok_or_else(|| unknown("bucket", name))?,
                    ),
                };
                let want = Want::Held {
                    origin,
                    folder: source.folder.clone(),
                    name: source.name.clone(),
                };
                Ok((want, Some(source.load)))
            })
            .collect::<Result<VecDeque<_>, String>>()?;
        if wants.is_empty() {
            return Err(format!("{} has nothing in it.", saved.name));
        }
        Ok(Self {
            wants,
            title: Some(saved.name.clone()),
            save: None,
        })
    }
}

enum Then {
    Browse { path: String, folder_only: bool },
    Held { folder: String, name: String },
}

enum Step {
    Next,
    Connecting {
        origin: Origin,
        load: Load,
        then: Then,
    },
    Browsing {
        origin: Origin,
        load: Load,
        folder: String,
        file: Option<String>,
        above: bool,
        first: Option<String>,
    },
    Picking,
    Creating(String),
}

struct Opening {
    request: Request,
    sources: Vec<(Found, Load)>,
    connected: HashSet<Location>,
    step: Step,
}

pub fn label(server: &Server) -> &str {
    if server.name.contains('@') {
        &server.host
    } else {
        &server.name
    }
}

fn title(sources: &[(Found, Load)]) -> String {
    let Some((first, _)) = sources.first() else {
        return "logs".into();
    };
    let place = first
        .origin
        .label()
        .map(|label| format!("{label}:"))
        .unwrap_or_default();
    let last = |folder: &str| {
        let part = folder.rsplit('/').find(|part| !part.is_empty());
        part.map_or_else(|| "all files".to_string(), |part| format!("{part}/"))
    };
    let named = |found: &Found| {
        if found.set.name == EVERY_FILE {
            last(&found.folder)
        } else {
            found.set.name.clone()
        }
    };
    if sources.len() == 1 {
        return format!("{place}{}", named(first));
    }
    let together = sources
        .iter()
        .all(|(found, _)| found.folder == first.folder && found.origin == first.origin);
    if together {
        format!("{place}{}", last(&first.folder))
    } else {
        format!("{place}{} +{}", named(first), sources.len() - 1)
    }
}

fn add_sources(link: &Link, project: ProjectId, sources: &[(Found, Load)]) {
    let mut groups: Vec<(Location, Load, Vec<&Found>)> = Vec::new();
    for (found, load) in sources {
        let location = found.origin.location();
        if found.set.name == EVERY_FILE {
            link.send(Command::AddFolder {
                project,
                location,
                folder: found.folder.clone(),
                load: *load,
            });
            continue;
        }
        match groups
            .iter_mut()
            .find(|group| group.0 == location && group.1 == *load)
        {
            Some(group) => group.2.push(found),
            None => groups.push((location, *load, vec![found])),
        }
    }
    for (location, load, held) in groups {
        link.send(match location {
            Location::ThisComputer => Command::AddFiles {
                project,
                paths: held
                    .iter()
                    .filter_map(|found| found.set.files.first())
                    .map(|file| file.path.clone().into())
                    .collect(),
                load,
            },
            location => Command::AddRemote {
                project,
                location,
                sets: held.iter().map(|found| found.set.clone()).collect(),
                load,
            },
        });
    }
}

fn now() -> Millis {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as Millis)
}

pub fn end_around(tab: &mut Tab) {
    if let Some(around) = tab.around.take() {
        tab.follow = around.followed;
    }
}

pub struct Before {
    search: Search,
    follow: bool,
    line: Option<LineId>,
}

pub struct App {
    pub link: Link,
    pub files: Arc<dyn Place>,
    pub targets: Targets,
    store: Store,
    kept_columns: Columns,
    local_clock: Clock,
    pub clock: Clock,
    pub load: Option<Load>,
    pub workspace: Arc<Workspace>,
    pub tabs: Vec<Tab>,
    pub current: usize,
    pub screen: Screen,
    pub home: Home,
    pub modal: Option<Modal>,
    pub questions: VecDeque<(u64, Question)>,
    pub secret: Input,
    pub notice: Option<Notice>,
    opening: Option<Opening>,
    waiting: VecDeque<Request>,
    requests: u64,
    named: u64,
    pub height: usize,
    pub hits: Hits,
    pub hover: Option<Spot>,
    pub pointer: (u16, u16),
    pub focus: Focus,
    pub sidebar: bool,
    pub details: bool,
    pub side_shown: bool,
    pub details_shown: bool,
    pub side_fits: bool,
    pub details_fit: bool,
    pub level_at: usize,
    pub file_at: usize,
    pub file_top: usize,
    pub detail_top: usize,
    pub detail_at: usize,
    pub reveal: bool,
    pub detail_line: Option<LineId>,
    pub detail_fields: Vec<(String, String)>,
    pub scale: Option<Scale>,
    pub drag: Option<Drag>,
    pub clicked: Option<(Instant, Spot)>,
    pub before_search: Option<Before>,
    pub pressed: Option<LineId>,
    pub wrap: bool,
    pub columns: Columns,
    pub shift: usize,
    pub quit: bool,
    pub redraw: bool,
    pub suspend: bool,
    pub ring: Vec<Stop>,
    pub button: Option<Stop>,
    pub choice: Option<Spot>,
    pub count: Option<usize>,
    pub pending: Binding,
    pub yanking: Option<usize>,
    pub keys: Keymap,
    pub keys_file: Option<PathBuf>,
    pub chart_at: usize,
    pub chart_from: Option<usize>,
    pub line_end: bool,
    pub searched_live: bool,
    pub details_beside: bool,
}

impl App {
    pub fn new(
        link: Link,
        files: Arc<dyn Place>,
        targets: Targets,
        store: Store,
        clock: Clock,
        load: Option<Load>,
    ) -> Self {
        let mut store = store;
        let columns = store.columns().unwrap_or_default();
        Self {
            link,
            files,
            targets,
            store,
            local_clock: clock,
            clock,
            load,
            workspace: Arc::default(),
            tabs: Vec::new(),
            current: 0,
            screen: Screen::Home,
            home: Home {
                input: Input::default(),
                saved: Vec::new(),
                at: 0,
                typing: true,
            },
            modal: None,
            questions: VecDeque::new(),
            secret: Input::secret(),
            notice: None,
            opening: None,
            waiting: VecDeque::new(),
            requests: 0,
            named: 0,
            height: 20,
            hits: Hits::default(),
            hover: None,
            pointer: (0, 0),
            focus: Focus::Logs,
            sidebar: true,
            details: true,
            side_shown: false,
            details_shown: false,
            side_fits: true,
            details_fit: true,
            level_at: 0,
            file_at: 0,
            file_top: 0,
            detail_top: 0,
            detail_at: 0,
            reveal: false,
            detail_line: None,
            detail_fields: Vec::new(),
            scale: None,
            drag: None,
            clicked: None,
            before_search: None,
            pressed: None,
            wrap: false,
            columns,
            kept_columns: columns,
            shift: 0,
            quit: false,
            redraw: false,
            suspend: false,
            ring: Vec::new(),
            button: None,
            choice: None,
            count: None,
            pending: Binding::new(),
            yanking: None,
            keys: Keymap::default(),
            keys_file: None,
            chart_at: 0,
            chart_from: None,
            line_end: false,
            searched_live: false,
            details_beside: false,
        }
    }

    pub fn use_keys(&mut self, file: Option<PathBuf>) {
        if let Some(file) = &file {
            let (keys, mut problems) = Keymap::load(file);
            self.keys = keys;
            let more = problems.len().saturating_sub(3);
            if more > 0 {
                problems.truncate(3);
                problems.push(format!("And {more} more."));
            }
            if !problems.is_empty() {
                self.fail(format!("keybindings.toml, {}", problems.join(" ")));
            }
        }
        self.keys_file = file;
    }

    pub fn forget_keys(&mut self) {
        self.pending.clear();
        self.yanking = None;
    }

    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.current)
    }

    pub fn file_ids(&self) -> Vec<FileId> {
        self.tab()
            .map(|tab| file_rows(tab).iter().map(|file| file.0).collect())
            .unwrap_or_default()
    }

    fn set_notice(&mut self, text: impl Into<String>, bad: bool) {
        self.notice = Some(Notice {
            text: text.into(),
            bad,
            until: Instant::now() + NOTICE,
        });
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.set_notice(text, false);
    }

    pub fn fail(&mut self, text: impl Into<String>) {
        self.set_notice(text, true);
    }

    fn keep_columns(&mut self) -> bool {
        if self.columns == self.kept_columns {
            return false;
        }
        self.kept_columns = self.columns;
        let Err(problem) = self.store.keep_columns(self.columns) else {
            return false;
        };
        self.fail(problem.to_string());
        true
    }

    pub fn tick(&mut self) -> bool {
        let mut changed = self.keep_columns();
        if self
            .notice
            .as_ref()
            .is_some_and(|notice| notice.until <= Instant::now())
        {
            self.notice = None;
            changed = true;
        }
        let counting = self.tab().is_some_and(|tab| {
            tab.status
                .values()
                .any(|status| matches!(status, Status::Retrying { .. }))
        });
        changed || counting
    }

    pub fn open_text(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        match self.targets.want(text) {
            Ok(want) => self.open(Request::of(vec![want])),
            Err(why) => self.fail(why),
        }
    }

    pub fn open_saved(&mut self, saved: &Saved) {
        match Request::saved(saved, &self.targets) {
            Ok(request) => self.open(request),
            Err(why) => self.fail(why),
        }
    }

    pub fn open(&mut self, request: Request) {
        if self.opening.is_some() {
            self.waiting.push_back(request);
            return;
        }
        self.opening = Some(Opening {
            request,
            sources: Vec::new(),
            connected: HashSet::new(),
            step: Step::Next,
        });
        self.advance();
    }

    fn advance(&mut self) {
        loop {
            let Some(opening) = &mut self.opening else {
                return;
            };
            opening.step = Step::Next;
            let Some((want, saved_load)) = opening.request.wants.pop_front() else {
                return self.create();
            };
            let load = self.load.or(saved_load).unwrap_or_default();
            match want {
                Want::Ready(found) => opening.sources.push((*found, load)),
                Want::Local(text) => match open::local(self.files.as_ref(), &text) {
                    Ok(found) => {
                        if !self.take(found, load, text) {
                            return;
                        }
                    }
                    Err(why) => self.fail(why),
                },
                Want::Remote {
                    server,
                    path,
                    folder_only,
                } => {
                    self.link.send(Command::Connect(server.clone()));
                    let then = Then::Browse { path, folder_only };
                    let origin = Origin::Server(server);
                    opening.step = Step::Connecting { origin, load, then };
                    return;
                }
                Want::Cloud {
                    bucket,
                    path,
                    folder_only,
                } => {
                    self.link.send(Command::ConnectBucket(bucket.clone()));
                    let then = Then::Browse { path, folder_only };
                    let origin = Origin::Cloud(bucket);
                    opening.step = Step::Connecting { origin, load, then };
                    return;
                }
                Want::Held {
                    origin,
                    folder,
                    name,
                } => match connecting(&origin) {
                    Some(connect) if !opening.connected.contains(&origin.location()) => {
                        self.link.send(connect);
                        let then = Then::Held { folder, name };
                        opening.step = Step::Connecting { origin, load, then };
                        return;
                    }
                    _ => {
                        let found = Found::held(origin, &folder, &name);
                        opening.sources.push((found, load));
                    }
                },
            }
        }
    }

    fn take(&mut self, found: Vec<Found>, load: Load, place: String) -> bool {
        let likely = found.iter().filter(|found| found.likely).count();
        let alone = found.len() == 1;
        let Some(opening) = &mut self.opening else {
            return false;
        };
        if !alone && (likely == 0 || likely > MOST_TOGETHER) {
            let mut found = found;
            found.sort_by_key(|found| !found.likely);
            let choices = found
                .into_iter()
                .map(|found| Choice {
                    found,
                    load,
                    on: false,
                })
                .collect();
            opening.step = Step::Picking;
            self.modal = Some(Modal::Pick {
                choices,
                at: 0,
                place,
            });
            return false;
        }
        let skipped = if alone { 0 } else { found.len() - likely };
        opening.sources.extend(
            found
                .into_iter()
                .filter(|found| alone || found.likely)
                .map(|found| (found, load)),
        );
        if skipped > 0 {
            self.say(format!(
                "Left out {} that don’t look like logs. Open one by its path to read it.",
                text::counted(skipped, "file")
            ));
        }
        true
    }

    pub fn pick(&mut self) {
        let Some(Modal::Pick { choices, at, .. }) = self.modal.take() else {
            return;
        };
        let Some(opening) = &mut self.opening else {
            return;
        };
        let ticked = choices.iter().any(|choice| choice.on);
        opening.sources.extend(
            choices
                .into_iter()
                .enumerate()
                .filter(|(index, choice)| if ticked { choice.on } else { *index == at })
                .map(|(_, choice)| (choice.found, choice.load)),
        );
        self.advance();
    }

    fn create(&mut self) {
        let Some(opening) = &mut self.opening else {
            return;
        };
        if opening.sources.is_empty() {
            return self.next_opening();
        }
        self.named += 1;
        let name = format!("open {}", self.named);
        opening.step = Step::Creating(name.clone());
        self.link.send(Command::Change(Change::CreateProject(name)));
    }

    fn created(&mut self, project: ProjectId) {
        let Some(opening) = self.opening.take() else {
            return;
        };
        let sources = opening.sources;
        add_sources(&self.link, project, &sources);
        self.requests += 1;
        self.link.send(Command::Open {
            request: self.requests,
            project,
            sources: None,
            stream: true,
        });
        let title = opening.request.title.unwrap_or_else(|| title(&sources));
        self.tabs
            .push(Tab::new(title, project, self.requests, sources));
        self.current = self.tabs.len() - 1;
        self.screen = Screen::Logs;
        self.focus = Focus::Logs;
        self.shift = 0;
        self.home.input = Input::default();
        if matches!(self.modal, Some(Modal::Forget { .. })) {
            self.modal = None;
        }
        if let Some(name) = opening.request.save {
            self.save_as(&name);
        }
        self.next_opening();
    }

    fn next_opening(&mut self) {
        self.opening = None;
        if let Some(request) = self.waiting.pop_front() {
            self.open(request);
        }
    }

    pub fn busy(&self) -> Option<String> {
        match &self.opening.as_ref()?.step {
            Step::Connecting { origin, .. } => Some(format!(
                "Connecting to {}…",
                origin.label().unwrap_or_default()
            )),
            Step::Browsing { origin, folder, .. } => {
                Some(format!("Looking in {}…", origin.address(folder)))
            }
            Step::Creating(_) => Some("Opening…".into()),
            Step::Next | Step::Picking => None,
        }
    }

    pub fn cancel_opening(&mut self) -> bool {
        let stoppable = self
            .opening
            .as_ref()
            .is_some_and(|opening| !matches!(opening.step, Step::Creating(_)));
        if stoppable {
            self.opening = None;
            self.waiting.clear();
            if matches!(self.modal, Some(Modal::Pick { .. })) {
                self.modal = None;
            }
        }
        stoppable
    }

    fn connected(&mut self, location: Location) {
        let Some(opening) = &mut self.opening else {
            return;
        };
        if !matches!(&opening.step, Step::Connecting { origin, .. } if origin.location() == location)
        {
            return;
        }
        let Step::Connecting { origin, load, then } =
            std::mem::replace(&mut opening.step, Step::Next)
        else {
            return;
        };
        opening.connected.insert(location);
        match then {
            Then::Browse { path, folder_only } => {
                self.link.send(Command::Browse {
                    location: origin.location(),
                    folder: path.clone(),
                });
                opening.step = Step::Browsing {
                    origin,
                    load,
                    folder: path,
                    file: None,
                    above: folder_only,
                    first: None,
                };
            }
            Then::Held { folder, name } => {
                let found = Found::held(origin, &folder, &name);
                opening.sources.push((found, load));
                self.advance();
            }
        }
    }

    fn browse_above(&mut self, why: String) {
        let Some(opening) = &mut self.opening else {
            return;
        };
        let Step::Browsing {
            origin,
            folder,
            file,
            above,
            first,
            ..
        } = &mut opening.step
        else {
            return;
        };
        let cloud = matches!(origin, Origin::Cloud(_));
        let parent = match folder.rsplit_once('/') {
            Some((parent, name)) => {
                let parent = if parent.is_empty() && !cloud {
                    "/"
                } else {
                    parent
                };
                Some((parent.to_string(), name.to_string()))
            }
            None => cloud.then(|| (String::new(), folder.clone())),
        };
        let Some((parent, name)) = parent.filter(|(_, name)| !*above && !name.is_empty()) else {
            let why = first.take().unwrap_or(why);
            self.fail(why);
            return self.advance();
        };
        self.link.send(Command::Browse {
            location: origin.location(),
            folder: parent.clone(),
        });
        (*folder, *file, *above) = (parent, Some(name), true);
        first.get_or_insert(why);
    }

    fn listed(&mut self, location: &Location, folders: &[String], sets: Vec<FileSet>) {
        let Some(Opening {
            step:
                Step::Browsing {
                    origin,
                    load,
                    folder,
                    file,
                    ..
                },
            ..
        }) = &self.opening
        else {
            return;
        };
        if *location != origin.location() {
            return;
        }
        let load = *load;
        let asked = match file {
            Some(file) if folder.is_empty() => file.clone(),
            Some(file) => format!("{}/{file}", folder.trim_end_matches('/')),
            None => folder.clone(),
        };
        let place = origin.address(&asked);
        let found = open::remote_found(origin, folder, sets, file.as_deref());
        if found.is_empty() {
            let why = match origin {
                Origin::Cloud(_) if file.is_none() && !folders.is_empty() => {
                    only_folders(&place, folders)
                }
                _ => format!("There are no logs at {place}."),
            };
            return self.browse_above(why);
        }
        if self.take(found, load, place) {
            self.advance();
        }
    }

    fn step_failed(&mut self, why: String) -> bool {
        match self.opening.as_ref().map(|opening| &opening.step) {
            Some(Step::Connecting { .. }) => {
                self.fail(why);
                self.advance();
            }
            Some(Step::Browsing { .. }) => self.browse_above(why),
            _ => return false,
        }
        true
    }

    fn tab_of(&mut self, session: SessionId) -> Option<(&mut Tab, &Link)> {
        self.tabs
            .iter_mut()
            .find(|tab| tab.session == Some(session))
            .map(|tab| (tab, &self.link))
    }

    pub fn update(&mut self, update: Update) {
        match update {
            Update::Workspace(workspace) => {
                self.workspace = workspace;
                if let Some(Opening {
                    step: Step::Creating(name),
                    ..
                }) = &self.opening
                    && let Some(project) = self
                        .workspace
                        .projects
                        .iter()
                        .find(|project| project.name == *name)
                {
                    let id = project.id;
                    self.created(id);
                }
            }
            Update::Opened { request, session } => {
                let waiting = self
                    .tabs
                    .iter_mut()
                    .find(|tab| tab.request == request && tab.session.is_none());
                match waiting {
                    Some(tab) => {
                        tab.session = Some(session);
                        tab.refilter(&self.link);
                    }
                    None => self.link.send(Command::Close(session)),
                }
            }
            Update::Ready(session) => {
                if let Some((tab, _)) = self.tab_of(session) {
                    tab.ready = true;
                }
            }
            Update::Rows {
                session,
                view,
                trimmed,
                from,
                rows,
                start,
                length,
                before,
                total,
                counts,
            } => {
                let Some((tab, link)) = self.tab_of(session) else {
                    return;
                };
                if view != tab.number && view != tab.drawn {
                    return;
                }
                if view != tab.drawn {
                    (tab.requested, tab.chased) = (None, None);
                }
                tab.drawn = view;
                (tab.before, tab.total, tab.counts) = (before, total, counts);
                match tab.take_rows(trimmed, from, rows, start, length) {
                    Some(line) => tab.scroll(link, Goto::Line(line)),
                    None => tab.pin(link),
                }
                if tab.follow && tab.end() < tab.length {
                    tab.scroll(link, Goto::Latest);
                }
                if tab.seek_match && view == tab.number {
                    tab.seek_match = false;
                    let on_match = !tab.follow
                        && matches!(tab.row(tab.cursor), Some(Row::Line { hit: true, .. }));
                    let newer = tab.search.newer;
                    let found = match tab.origin.take() {
                        Some(origin) => {
                            let found = tab.step_from(link, origin, newer);
                            if !found {
                                tab.go_back(link, origin);
                            }
                            found
                        }
                        None => on_match || tab.step_match(link, newer),
                    };
                    if !found {
                        let why = no_matches(tab.counts.matches);
                        if !self.typing_search() {
                            self.fail(why);
                        }
                    }
                }
            }
            Update::Earlier {
                session,
                view,
                trimmed,
                rows,
                start,
                length,
                before,
                total,
                counts,
            } => {
                let Some((tab, link)) = self.tab_of(session) else {
                    return;
                };
                if view != tab.number && view != tab.drawn {
                    return;
                }
                tab.drawn = view;
                (tab.before, tab.total, tab.counts) = (before, total, counts);
                match tab.take_earlier(trimmed, rows, start, length) {
                    Some(line) => tab.scroll(link, Goto::Line(line)),
                    None => tab.pin(link),
                }
            }
            Update::LoadingEarlier { session, loading } => {
                if let Some((tab, _)) = self.tab_of(session) {
                    tab.loading_earlier = loading;
                }
            }
            Update::Copied {
                text: copied,
                lines,
                total,
                ..
            } => self.copied(&copied, lines, total),
            Update::Hit {
                session,
                view,
                line,
            } => {
                let mut told = None;
                if let Some((tab, link)) = self.tab_of(session)
                    && (view == tab.drawn || view == tab.number)
                {
                    told = tab.hit(link, line);
                }
                if let Some(note) = told {
                    self.say(note);
                }
            }
            Update::Overview { session, overview } => {
                if let Some((tab, _)) = self.tab_of(session) {
                    if tab.follow {
                        tab.left_at = overview.arrived;
                    }
                    tab.overview = overview;
                }
            }
            Update::Status {
                session,
                source,
                status,
            } => {
                if let Some((tab, _)) = self.tab_of(session) {
                    tab.status.insert(source, status);
                }
            }
            Update::ConnectFailed { problem, .. } => self.fail(problem.to_string()),
            Update::Connected(name) => self.connected(Location::Server(name)),
            Update::BucketConnected(name) => self.connected(Location::Cloud(name)),
            Update::Folder {
                location,
                folders,
                sets,
                ..
            } => self.listed(&location, &folders, sets),
            Update::Question { id, question } => self.questions.push_back((id, question)),
            Update::Withdrawn(id) => {
                if self.questions.front().is_some_and(|(held, _)| *held == id) {
                    self.secret = Input::secret();
                }
                self.questions.retain(|(held, _)| *held != id);
            }
            Update::Problem { session, problem } => {
                let why = problem.to_string();
                if session.is_some() || !self.step_failed(why.clone()) {
                    self.fail(why);
                }
            }
            Update::Page { .. } | Update::Sample { .. } | Update::Servers(_) => {}
        }
    }

    pub fn copied(&mut self, copied: &str, lines: usize, total: usize) {
        if lines == 0 {
            return self.fail("There was nothing to copy.");
        }
        match clipboard::copy(&text::for_copy(copied)) {
            Ok(how) => {
                let short = if total > lines {
                    format!(" of {}; that’s the most at once", text::grouped(total))
                } else {
                    String::new()
                };
                self.say(format!(
                    "Copied {}{short}{how}.",
                    text::counted(lines, "line")
                ));
            }
            Err(why) => self.fail(why),
        }
    }

    pub fn copy(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let (Some(session), Some(span)) = (tab.session, tab.selected()) else {
            return;
        };
        tab.anchor = None;
        self.link.send(Command::Copy {
            session,
            spans: vec![span],
            left_out: Vec::new(),
        });
    }

    pub fn close_tab(&mut self) {
        if self.current >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(self.current);
        if let Some(session) = tab.session {
            self.link.send(Command::Close(session));
        }
        for source in self.workspace.sources_of(tab.project) {
            self.link
                .send(Command::Change(Change::RemoveSource(source.id)));
        }
        self.link
            .send(Command::Change(Change::DeleteProject(tab.project)));
        self.current = self.current.min(self.tabs.len().saturating_sub(1));
        self.shift = 0;
        if self.tabs.is_empty() {
            self.show_home();
        }
    }

    pub fn switch_tab(&mut self, forward: bool) {
        let count = self.tabs.len();
        if count > 1 {
            let step = if forward { 1 } else { count - 1 };
            self.current = (self.current + step) % count;
            self.shift = 0;
        }
    }

    pub fn show_home(&mut self) {
        self.screen = Screen::Home;
        self.modal = None;
        (self.button, self.count) = (None, None);
        self.forget_keys();
        match self.store.projects() {
            Ok(saved) => self.home.saved = saved,
            Err(problem) => self.fail(problem.to_string()),
        }
        self.home.at = self.home.at.min(self.home.saved.len().saturating_sub(1));
        self.home.typing = self.home.saved.is_empty();
    }

    pub fn save_as(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let sources: Vec<SavedSource> = tab
            .sources
            .iter()
            .map(|(found, load)| SavedSource {
                location: found.origin.location(),
                folder: found.folder.clone(),
                name: found.set.name.clone(),
                load: *load,
            })
            .collect();
        let mut servers: Vec<Server> = Vec::new();
        let mut buckets: Vec<Bucket> = Vec::new();
        for (found, _) in &tab.sources {
            match &found.origin {
                Origin::Server(server) if !servers.iter().any(|s| s.name == server.name) => {
                    servers.push(server.clone());
                }
                Origin::Cloud(bucket) if !buckets.iter().any(|b| b.name == bucket.name) => {
                    buckets.push(bucket.clone());
                }
                _ => {}
            }
        }
        match self.store.save(name, &sources, &servers, &buckets) {
            Ok(()) => {
                tab.title = name.into();
                let quoted = if name.contains(' ') {
                    format!("\"{name}\"")
                } else {
                    name.into()
                };
                self.say(format!("Saved. Open it with pulse-tui -p {quoted}"));
            }
            Err(problem) => self.fail(problem.to_string()),
        }
    }

    pub fn forget(&mut self, name: &str) {
        let gone = self.store.forget(name);
        self.show_home();
        match gone {
            Ok(true) => self.say(format!("Deleted the saved project {name}.")),
            Ok(false) => {}
            Err(problem) => self.fail(problem.to_string()),
        }
    }

    pub fn answer(&mut self, answer: Answer) {
        if let Some((question, _)) = self.questions.pop_front() {
            self.link.send(Command::Answer { question, answer });
        }
        self.secret = Input::secret();
    }

    pub fn submit_secret(&mut self) {
        let secret = Secret::new(self.secret.take());
        self.answer(Answer::Secret(secret));
    }

    pub fn typing_search(&self) -> bool {
        matches!(
            self.modal,
            Some(Modal::Prompt {
                kind: Prompt::Search { .. },
                ..
            })
        )
    }

    pub fn start_search(&mut self, newer: bool, fresh: bool) {
        let Some(tab) = self.tabs.get(self.current) else {
            return;
        };
        let search = tab.search.clone();
        self.before_search = Some(Before {
            search: search.clone(),
            follow: tab.follow,
            line: tab.cursor_line,
        });
        self.searched_live = false;
        let text = if fresh { String::new() } else { search.text };
        self.modal = Some(Modal::Prompt {
            kind: Prompt::Search {
                regex: search.regex,
                match_case: search.match_case,
                newer,
                fresh,
            },
            input: Input::new(text),
        });
    }

    pub fn typed_search(&self) -> Option<Search> {
        let Some(Modal::Prompt {
            kind:
                Prompt::Search {
                    regex,
                    match_case,
                    newer,
                    ..
                },
            input,
        }) = &self.modal
        else {
            return None;
        };
        let tab = self.tab()?;
        Some(Search {
            text: input.text().to_string(),
            regex: *regex,
            match_case: *match_case,
            only_matches: tab.search.only_matches,
            newer: *newer,
        })
    }

    pub fn try_search(&mut self) {
        const LIVE: usize = 300_000;
        let live = self.tab().is_some_and(|tab| tab.total <= LIVE);
        if let Some(search) = self.typed_search()
            && live
            && self.apply_search(search)
        {
            self.searched_live = true;
            let fresh = self.typing_fresh_search();
            let origin = self.before_search.as_ref().filter(|_| fresh).map(origin);
            self.aim(origin);
        }
    }

    fn typing_fresh_search(&self) -> bool {
        matches!(
            self.modal,
            Some(Modal::Prompt {
                kind: Prompt::Search { fresh: true, .. },
                ..
            })
        )
    }

    fn aim(&mut self, origin: Option<Option<LineId>>) {
        if let Some(tab) = self.tabs.get_mut(self.current) {
            tab.origin = origin;
        }
    }

    pub fn keep_search(&mut self) {
        let fresh = self.typing_fresh_search();
        let Some(mut search) = self.typed_search() else {
            return;
        };
        self.modal = None;
        self.notice = None;
        let before = self.before_search.take();
        let origin = before.as_ref().filter(|_| fresh).map(origin);
        let previous = before.map(|before| before.search);
        if fresh
            && search.text.is_empty()
            && let Some(previous) = &previous
        {
            search = Search {
                newer: search.newer,
                ..previous.clone()
            };
        }
        let again = fresh
            && !self.searched_live
            && !search.text.is_empty()
            && previous.is_some_and(|previous| same(&previous, &search));
        let found = self.tab().map(|tab| tab.counts.matches);
        let newer = search.newer;
        if self.apply_search(search) {
            self.aim(origin);
            return;
        }
        if again {
            self.step_match(newer);
        } else if let Some(count) = found
            && self.tab().is_some_and(|tab| !tab.search.text.is_empty())
            && !matches!(count, MatchCount::Found(1..))
            && self.tab().is_some_and(|tab| tab.number == tab.drawn)
        {
            self.fail(no_matches(count));
        }
    }

    pub fn drop_search(&mut self) {
        self.modal = None;
        let Some(before) = self.before_search.take() else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let changed = !same(&tab.search, &before.search);
        if !changed {
            tab.search.newer = before.search.newer;
            return;
        }
        tab.search = before.search;
        tab.seek_match = false;
        tab.seeking = false;
        tab.follow = before.follow;
        if before.line.is_some() {
            tab.cursor_line = before.line;
        }
        tab.refilter(&self.link);
        if before.follow {
            tab.follow_on(&self.link);
        } else if let Some(line) = before.line {
            tab.jump = Some(line);
        }
    }

    pub fn apply_search(&mut self, search: Search) -> bool {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return false;
        };
        let search = Search {
            only_matches: search.only_matches && !search.text.is_empty(),
            ..search
        };
        if same(&tab.search, &search) {
            tab.search.newer = search.newer;
            return false;
        }
        self.search(search);
        true
    }

    pub fn search(&mut self, search: Search) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        end_around(tab);
        tab.seek_match = !search.text.is_empty();
        tab.origin = None;
        tab.search = Search {
            only_matches: search.only_matches && !search.text.is_empty(),
            ..search
        };
        tab.refilter(&self.link);
    }

    pub fn step_match(&mut self, newer: bool) {
        self.step_matches(newer, 1);
    }

    pub fn repeat_search(&mut self, same_way: bool, times: usize) {
        let newer = self.tab().is_some_and(|tab| tab.search.newer == same_way);
        self.step_matches(newer, times);
    }

    fn step_matches(&mut self, newer: bool, times: usize) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        if tab.search.text.is_empty() {
            let how = match self.keys.show(keymap::Command::SearchNewer) {
                key if key.is_empty() => "Search first.".into(),
                key => format!("Press {key} to search first."),
            };
            return self.say(how);
        }
        if tab.step_match(&self.link, newer) {
            tab.hops = times.saturating_sub(1).min(1_000);
        } else {
            let why = no_matches(tab.counts.matches);
            self.fail(why);
        }
    }

    pub fn only_matches(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        if tab.search.text.is_empty() {
            let search = self.keys.show(keymap::Command::SearchNewer);
            let only = self.keys.hint(Action::OnlyMatches);
            let how = if search.is_empty() || only.is_empty() {
                "Search first, then show only the matches.".into()
            } else {
                format!("Press {search} to search, then {only} shows only the matches.")
            };
            return self.say(how);
        }
        end_around(tab);
        tab.search.only_matches = !tab.search.only_matches;
        tab.refilter(&self.link);
    }

    pub fn time_range(&mut self, typed: &str) {
        let clock = self.clock;
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let newest = tab.overview.span.map_or_else(now, |(_, end)| end);
        match time::parse_range(typed, clock, newest) {
            Ok((range, label)) => {
                end_around(tab);
                (tab.range, tab.range_label) = (range, label);
                tab.refilter(&self.link);
            }
            Err(why) => self.fail(why),
        }
    }

    pub fn surroundings(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        if tab.around.is_some() {
            return self.leave_surroundings();
        }
        let Some(line) = tab.cursor_line else {
            return;
        };
        tab.around = Some(Around {
            at: line.at,
            step: 1,
            followed: tab.follow,
        });
        tab.follow = false;
        tab.refilter(&self.link);
        self.describe_surroundings();
    }

    pub fn widen(&mut self, wider: bool) {
        let Some(around) = self
            .tabs
            .get_mut(self.current)
            .and_then(|tab| tab.around.as_mut())
        else {
            return;
        };
        let step = if wider {
            (around.step + 1).min(MARGINS.len() - 1)
        } else {
            around.step.saturating_sub(1)
        };
        if step == around.step {
            return;
        }
        around.step = step;
        if let Some(tab) = self.tabs.get_mut(self.current) {
            tab.refilter(&self.link);
        }
        self.describe_surroundings();
    }

    fn describe_surroundings(&mut self) {
        if let Some(around) = self.tab().and_then(|tab| tab.around) {
            let at = self.clock.time(around.at);
            self.say(format!(
                "Everything within {} of {at}. + and - change that, Esc goes back.",
                MARGINS[around.step].1
            ));
        }
    }

    pub fn leave_surroundings(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.current) {
            end_around(tab);
            tab.refilter(&self.link);
            if tab.follow {
                tab.follow_on(&self.link);
            }
            self.notice = None;
        }
    }

    pub fn toggle_level(&mut self, name: &str) {
        if let Some(tab) = self.tabs.get_mut(self.current) {
            end_around(tab);
            if !tab.hidden_levels.remove(name) {
                tab.hidden_levels.insert(name.into());
            }
            tab.refilter(&self.link);
        }
    }

    pub fn show_all_levels(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.current)
            && !tab.hidden_levels.is_empty()
        {
            end_around(tab);
            tab.hidden_levels.clear();
            tab.refilter(&self.link);
        }
    }

    pub fn toggle_file(&mut self, file: FileId) {
        if let Some(tab) = self.tabs.get_mut(self.current) {
            end_around(tab);
            if !tab.hidden_files.remove(&file) {
                tab.hidden_files.insert(file);
            }
            tab.refilter(&self.link);
        }
    }

    pub fn show_all_files(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.current)
            && !tab.hidden_files.is_empty()
        {
            end_around(tab);
            tab.hidden_files.clear();
            tab.refilter(&self.link);
        }
    }

    pub fn load_earlier(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let Some(session) = tab.session.filter(|_| tab.ready && !tab.loading_earlier) else {
            return;
        };
        if !tab.overview.has_earlier {
            return self.say("That’s the start of what’s there.");
        }
        tab.loading_earlier = true;
        self.link.send(Command::LoadEarlier(session));
    }

    pub fn load_everything(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        if tab
            .sources
            .iter()
            .all(|(_, load)| *load == Load::Everything)
        {
            return self.say("Whole files are already loaded.");
        }
        for (_, load) in &mut tab.sources {
            *load = Load::Everything;
        }
        add_sources(&self.link, tab.project, &tab.sources);
        self.say("Loading whole files…");
    }

    pub fn reconnect(&mut self, on: bool) {
        let Some(tab) = self.tabs.get(self.current) else {
            return;
        };
        let Some(session) = tab.session else {
            return;
        };
        let mut any = false;
        for source in self.workspace.sources_of(tab.project) {
            if source.location == Location::ThisComputer {
                continue;
            }
            let down = matches!(
                tab.status.get(&source.id),
                Some(Status::Disconnected | Status::Retrying { .. } | Status::Failed(_))
            );
            let command = match (on, down) {
                (true, true) => Command::TryNow {
                    session,
                    source: source.id,
                },
                (false, false) => Command::Disconnect {
                    session,
                    source: source.id,
                },
                _ => continue,
            };
            self.link.send(command);
            any = true;
        }
        if !any {
            self.say(if on {
                "Nothing needs reconnecting."
            } else {
                "There’s no connection to close."
            });
        }
    }

    pub fn detail(&mut self) {
        if let Some(tab) = self.tab()
            && let Some(Row::Line { line, .. }) = tab.row(tab.cursor)
        {
            self.modal = Some(Modal::Detail {
                line: line.clone(),
                top: 0,
            });
        }
    }

    pub fn toggle_column(&mut self, at: usize) {
        if let Some(column) = Column::ALL.get(at) {
            self.columns.toggle(*column);
        }
    }

    pub fn toggle_utc(&mut self) {
        self.clock = if self.clock == Clock::UTC {
            self.local_clock
        } else {
            Clock::UTC
        };
        self.say(format!("Times are shown in {}.", time::zone(self.clock)));
    }
}

fn connecting(origin: &Origin) -> Option<Command> {
    match origin {
        Origin::Computer => None,
        Origin::Server(server) => Some(Command::Connect(server.clone())),
        Origin::Cloud(bucket) => Some(Command::ConnectBucket(bucket.clone())),
    }
}

fn only_folders(place: &str, folders: &[String]) -> String {
    let shown: Vec<&str> = folders.iter().take(5).map(String::as_str).collect();
    let more = match folders.len() - shown.len() {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    format!(
        "{place} has no files of its own, only the folders {}{more}. Open one of them, or end the address with /* to read everything inside.",
        shown.join(", ")
    )
}

fn origin(before: &Before) -> Option<LineId> {
    before.line.filter(|_| !before.follow)
}

fn same(one: &Search, other: &Search) -> bool {
    one.text == other.text
        && one.regex == other.regex
        && one.match_case == other.match_case
        && one.only_matches == other.only_matches
}

fn no_matches(count: MatchCount) -> &'static str {
    match count {
        MatchCount::InvalidPattern => "That isn’t a valid pattern.",
        _ => "No matches.",
    }
}
