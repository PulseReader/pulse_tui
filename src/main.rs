mod app;
mod args;
#[cfg(test)]
mod flows;
mod input;
mod paths;
mod store;
mod ui;

use std::{
    env,
    fs::OpenOptions,
    io::{self, IsTerminal, Write},
    mem,
    os::fd::AsRawFd,
    panic,
    path::Path,
    process::ExitCode,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::Duration,
};

use pulse_cloud::CloudClient;
use pulse_core::{
    Answer, Ask, Bucket, Clock, Clouds, Keeper, Load, Place, Problem, Question, Server, Servers,
    Workspace,
};
use pulse_engine::{Diagnostics, Engine, Parts, WINDOW};
use pulse_sources::LocalFiles;
use pulse_ssh::{Keyring, Remembering, SshClient};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    crossterm::{
        cursor,
        event::{
            self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste,
            EnableMouseCapture, Event as Input,
        },
        execute,
        terminal::{
            Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
            enable_raw_mode,
        },
    },
};

use crate::{
    app::open::{SignInChoice, Targets},
    app::tab::Link,
    app::{App, Event, Request},
    args::{Options, Wanted},
    store::Store,
};

const KEYCHAIN: &str = "PulseReader TUI";
const TICK: Duration = Duration::from_millis(250);

static STOPPED: AtomicBool = AtomicBool::new(false);
static ERRORS: AtomicI32 = AtomicI32::new(-1);

struct Unsaved;

impl Keeper for Unsaved {
    fn load(&mut self) -> Result<Workspace, Problem> {
        Ok(Workspace::default())
    }

    fn save(&mut self, _: &Workspace) -> Result<(), Problem> {
        Ok(())
    }
}

struct Telling<S> {
    held: S,
    told: Sender<Event>,
}

struct Heard<'a> {
    ask: &'a dyn Ask,
    told: &'a Sender<Event>,
}

impl<S: Servers> Servers for Telling<S> {
    fn known(&self) -> Vec<Server> {
        self.held.known()
    }

    fn connect(&self, server: &Server, ask: &dyn Ask) -> Result<Arc<dyn Place>, Problem> {
        let heard = Heard {
            ask,
            told: &self.told,
        };
        self.held.connect(server, &heard)
    }
}

impl<C: Clouds> Clouds for Telling<C> {
    fn connect(&self, bucket: &Bucket, ask: &dyn Ask) -> Result<Arc<dyn Place>, Problem> {
        let heard = Heard {
            ask,
            told: &self.told,
        };
        self.held.connect(bucket, &heard)
    }

    fn forget(&self, bucket: &Bucket) -> Result<(), Problem> {
        self.held.forget(bucket)
    }
}

impl Ask for Heard<'_> {
    fn ask(&self, question: Question) -> Option<Answer> {
        self.ask.ask(question)
    }

    fn tell(&self, problem: Problem) {
        let _ = self.told.send(Event::Told(problem));
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("pulse-tui: {message}");
            ExitCode::FAILURE
        }
    }
}

fn print(text: &str) {
    let _ = writeln!(io::stdout(), "{}", text.trim_end());
}

fn run() -> Result<(), String> {
    let mut store = Store::new(paths::data_folder());
    let failed = |problem: Problem| problem.to_string();
    match args::parse(env::args().skip(1))? {
        Wanted::Help => print(args::HELP),
        Wanted::Version => print(concat!("pulse-tui ", env!("CARGO_PKG_VERSION"))),
        Wanted::List => {
            let projects = store.projects().map_err(failed)?;
            if projects.is_empty() {
                print(
                    "No saved projects. Open logs with --save NAME, or type :w NAME in pulse-tui.",
                );
            }
            for project in projects {
                print(&ui::text::clean(&project.name));
                for source in &project.sources {
                    let line = format!("  {}", project.address(source));
                    print(&ui::text::clean(&line));
                }
            }
        }
        Wanted::Forget(name) => {
            if !store.forget(&name).map_err(failed)? {
                return Err(format!("There’s no saved project named {name}."));
            }
            print(&format!("Deleted {name}. The log files are untouched."));
        }
        Wanted::Run(options) => return view(*options, store),
    }
    Ok(())
}

fn local_offset_minutes() -> i64 {
    let mut parts: libc::tm = unsafe { mem::zeroed() };
    let now = unsafe { libc::time(ptr::null_mut()) };
    if unsafe { libc::localtime_r(&now, &mut parts) }.is_null() {
        return 0;
    }
    #[allow(clippy::useless_conversion)]
    let seconds = i64::from(parts.tm_gmtoff);
    seconds / 60
}

fn wanted(
    options: &Options,
    targets: &Targets,
    store: &mut Store,
) -> Result<Option<Request>, String> {
    let mut request = None;
    if let Some(name) = &options.project {
        let saved = store
            .find(name)
            .map_err(|problem| problem.to_string())?
            .ok_or_else(|| {
                format!("There’s no saved project named {name}. pulse-tui --projects lists them.")
            })?;
        request = Some(Request::saved(&saved, targets)?);
    }
    let wants = options
        .targets
        .iter()
        .map(|target| targets.want(target))
        .collect::<Result<Vec<_>, _>>()?;
    if !wants.is_empty() {
        let more = Request::of(wants);
        match &mut request {
            Some(request) => request.wants.extend(more.wants),
            None => request = Some(more),
        }
    }
    if let Some(request) = &mut request {
        request.save.clone_from(&options.save);
    }
    Ok(request)
}

fn view(options: Options, mut store: Store) -> Result<(), String> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("This needs a terminal. Run pulse-tui --help to see how to use it.".into());
    }
    if let Some(key) = options.key.as_ref().filter(|key| !key.is_file()) {
        return Err(format!("There’s no key file at {}.", key.display()));
    }
    let zone = if options.utc {
        Clock::UTC
    } else {
        Clock::minutes(local_offset_minutes())
    };
    let client = SshClient::new();
    let targets = Targets {
        known: client.known(),
        choice: SignInChoice {
            key: options.key.clone(),
            password: options.password,
        },
    };
    let request = wanted(&options, &targets, &mut store)?;
    let load = match options.lines {
        Some(lines) => Some(Load::LastLines(lines)),
        None => options.all.then_some(Load::Everything),
    };
    let data = paths::data_folder();
    let (events, received) = mpsc::channel();
    let ssh = Telling {
        held: Remembering::new(client, Arc::new(Keyring::new(KEYCHAIN))),
        told: events.clone(),
    };
    let cloud = Telling {
        held: CloudClient::new(Arc::new(pulse_cloud::Keyring::new(KEYCHAIN))),
        told: events.clone(),
    };
    let files: Arc<dyn Place> = Arc::new(LocalFiles::new());
    let engine = Engine::start(Parts {
        this_computer: files.clone(),
        servers: Arc::new(ssh),
        clouds: Arc::new(cloud),
        formats: pulse_parsers::built_in(zone),
        zone,
        keeper: Box::new(Unsaved),
        diagnostics: data
            .as_ref()
            .map(|data| Diagnostics::at(data.join("diagnostics.log"))),
        window: WINDOW,
    });
    let link = Link(engine.commands.clone());
    let mut app = App::new(link, files, targets, store, zone, load);
    app.use_keys(paths::keys_file());
    app.show_home();
    if let [target] = options.targets.as_slice() {
        app.home.input = crate::input::Input::new(target.clone());
        app.home.typing = true;
    }
    if let Some(request) = request {
        app.open(request);
    }
    let updates = engine.updates.clone();
    let forward = events.clone();
    thread::spawn(move || {
        while let Ok(update) = updates.recv_blocking() {
            if forward.send(Event::Engine(Box::new(update))).is_err() {
                break;
            }
        }
    });
    let shown = show(
        &mut app,
        events,
        &received,
        !options.no_mouse,
        data.as_deref(),
    );
    engine.stop(Duration::from_secs(2));
    shown.map_err(|error| format!("The terminal stopped working: {error}."))
}

extern "C" fn stop(_: libc::c_int) {
    STOPPED.store(true, Ordering::SeqCst);
}

fn hold_errors(data: Option<&Path>) {
    let file = data.and_then(|data| {
        std::fs::create_dir_all(data).ok()?;
        let mut open = OpenOptions::new();
        open.create(true).append(true);
        open.open(data.join("errors.log")).ok()
    });
    let file = file.or_else(|| OpenOptions::new().write(true).open("/dev/null").ok());
    let Some(file) = file else {
        return;
    };
    ERRORS.store(unsafe { libc::dup(2) }, Ordering::SeqCst);
    unsafe { libc::dup2(file.as_raw_fd(), 2) };
}

fn release_errors() {
    let held = ERRORS.swap(-1, Ordering::SeqCst);
    if held >= 0 {
        unsafe {
            libc::dup2(held, 2);
            libc::close(held);
        }
    }
}

fn enter(mouse: bool) -> io::Result<()> {
    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
    if mouse {
        execute!(io::stdout(), EnableMouseCapture)?;
    }
    Ok(())
}

fn leave() {
    let _ = execute!(
        io::stdout(),
        DisableMouseCapture,
        DisableBracketedPaste,
        LeaveAlternateScreen,
        cursor::Show
    );
    let _ = disable_raw_mode();
}

struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        leave();
        release_errors();
    }
}

fn show(
    app: &mut App,
    events: Sender<Event>,
    received: &Receiver<Event>,
    mouse: bool,
    data: Option<&Path>,
) -> io::Result<()> {
    let main = thread::current().id();
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        if thread::current().id() == main {
            leave();
            release_errors();
        }
        usual(panic);
    }));
    for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        unsafe { libc::signal(signal, stop as *const () as libc::sighandler_t) };
    }
    let guard = Guard;
    enter(mouse)?;
    hold_errors(data);
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    thread::spawn(move || {
        loop {
            match event::read() {
                Ok(input) => {
                    if events.send(Event::Input(input)).is_err() {
                        break;
                    }
                }
                Err(_) => {
                    let _ = events.send(Event::Stop);
                    break;
                }
            }
        }
    });
    let mut changed = true;
    while !app.quit && !STOPPED.load(Ordering::SeqCst) {
        if changed {
            terminal.draw(|frame| ui::draw(frame, app))?;
            changed = false;
        }
        match received.recv_timeout(TICK) {
            Ok(event) => {
                changed |= handle(app, event);
                for event in received.try_iter().take(200) {
                    changed |= handle(app, event);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        changed |= app.tick();
        if mem::take(&mut app.suspend) {
            leave();
            unsafe { libc::raise(libc::SIGTSTP) };
            enter(mouse)?;
            app.redraw = true;
        }
        if mem::take(&mut app.redraw) {
            execute!(io::stdout(), Clear(ClearType::All))?;
            terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
            changed = true;
        }
    }
    drop(guard);
    Ok(())
}

fn handle(app: &mut App, event: Event) -> bool {
    match event {
        Event::Input(Input::Key(key)) => app.key(key),
        Event::Input(Input::Mouse(mouse)) => return app.mouse(mouse),
        Event::Input(Input::Paste(pasted)) => app.paste(&pasted),
        Event::Input(_) => {}
        Event::Engine(update) => app.update(*update),
        Event::Told(problem) => app.fail(problem.to_string()),
        Event::Stop => app.quit = true,
    }
    true
}
