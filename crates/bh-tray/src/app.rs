//! The app on the main thread: the loop of the window system, and what happens on its events.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use bh_http::{LocalClient, LocalName};
use bh_node::{service_name, spec};
use tao::event::{Event as LoopEvent, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tokio::runtime::{Builder, Runtime};

use crate::arguments::Arguments;
use crate::instance::Instance;
use crate::protocol::Shared;
use crate::state::Look;
use crate::texts::{Language, Message, Texts, key};
use crate::tray::{self, Tray, View};
use crate::watch::{Attention, watch};
use crate::window::MainWindow;
use crate::{actions, files, system};

/// After a sign-in the taskbar can come later than the tray app.
const TRAY_ATTEMPTS: u32 = 20;
const TRAY_RETRY: Duration = Duration::from_secs(3);

/// What the other threads tell the main thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    /// Show the window, and in it the panel for a restart of the service.
    Open {
        restart: bool,
    },
    OpenLog,
    /// The service or the taskbar looks different now.
    Look {
        look: Look,
        is_light: bool,
    },
    /// Another language was chosen.
    Language,
    /// Try to make the tray icon.
    MakeTray {
        attempt: u32,
    },
    Exit,
}

struct App {
    shared: Arc<Shared>,
    attention: Arc<Attention>,
    runtime: Runtime,
    /// Where the web view keeps its files.
    view_folder: PathBuf,
    look: Look,
    /// Whether the taskbar is light.
    is_light: bool,
    tray: Option<Tray>,
    window: Option<MainWindow>,
}

/// Runs until the person ends the app. It returns only when the app could not start; otherwise the
/// process ends here.
pub(crate) fn run(
    arguments: Arguments,
    folder: PathBuf,
    instance: Instance,
) -> Result<(), Message> {
    let service = arguments.service;
    let name = service_name(service);
    let runtime = Builder::new_multi_thread()
        .worker_threads(1)
        .max_blocking_threads(8)
        .enable_all()
        .build()
        .map_err(|error| Message::new(key::NO_THREADS).with("reason", error))?;

    let event_loop = EventLoopBuilder::<Event>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    // It fails only when the loop has ended, and then nobody is left to tell.
    let tell = move |event| {
        let _ = proxy.send_event(event);
    };
    tray::listen(service, tell.clone());
    let show = tell.clone();
    instance
        .listen(move || show(Event::Open { restart: false }))
        .map_err(|error| Message::new(key::NO_THREADS).with("reason", error))?;

    let client = LocalClient::new(LocalName::for_service(name));
    let attention = Arc::new(Attention::default());
    runtime.spawn({
        let (client, attention, tell) = (client.clone(), Arc::clone(&attention), tell.clone());
        async move {
            let tell = |look, is_light| tell(Event::Look { look, is_light });
            watch(service, client, &attention, tell).await;
        }
    });

    // Web views with and without administrator rights cannot share a folder at the same time.
    let rights = if system::is_administrator() {
        "-administrator"
    } else {
        ""
    };
    let web_folder = files::web_folder();
    let texts = Texts::load(&web_folder, Language::current(Some(&folder)));
    let mut app = App {
        shared: Arc::new(Shared {
            service,
            client,
            web_folder,
            user_folder: folder.clone(),
            texts: RwLock::new(texts),
            choosing: AtomicBool::new(false),
            tell: Box::new(tell),
        }),
        attention,
        runtime,
        view_folder: folder.join(format!("view-{name}{rights}")),
        look: Look::first(),
        is_light: system::is_taskbar_light(),
        tray: None,
        window: None,
    };
    bh_log::info!(
        "The tray app {} starts for {} with the page in {}.",
        env!("CARGO_PKG_VERSION"),
        spec(service).display,
        app.shared.web_folder.display()
    );

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        match event {
            LoopEvent::NewEvents(StartCause::Init) => {
                app.make_tray(1);
                if arguments.show {
                    app.open(target, false);
                }
            }
            LoopEvent::UserEvent(Event::Exit) => {
                app.end();
                *flow = ControlFlow::Exit;
            }
            LoopEvent::UserEvent(event) => app.on(event, target),
            LoopEvent::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => app.hide(),
            _ => {}
        }
    })
}

impl App {
    fn on(&mut self, event: Event, target: &EventLoopWindowTarget<Event>) {
        match event {
            Event::Open { restart } => self.open(target, restart),
            Event::OpenLog => self.open_log(),
            Event::Look { look, is_light } => {
                let is_news = self.look != look;
                (self.look, self.is_light) = (look, is_light);
                let texts = self.shared.texts();
                if is_news {
                    let sentence = self.look.sentence(self.shared.service, &texts.in_english());
                    bh_log::info!("{sentence}");
                }
                self.show_look(&texts);
            }
            Event::Language => {
                let texts = self.shared.texts();
                self.show_look(&texts);
                if let Some(window) = &self.window {
                    window.set_title(self.shared.service, &texts);
                }
            }
            Event::MakeTray { attempt } => self.make_tray(attempt),
            // The loop itself does this one.
            Event::Exit => {}
        }
    }

    fn view<'a>(&'a self, texts: &'a Texts) -> View<'a> {
        View {
            service: self.shared.service,
            look: &self.look,
            is_light: self.is_light,
            texts,
        }
    }

    fn show_look(&self, texts: &Texts) {
        if let Some(tray) = &self.tray {
            tray.show(self.view(texts));
        }
    }

    fn make_tray(&mut self, attempt: u32) {
        let texts = self.shared.texts();
        match Tray::new(self.view(&texts)) {
            Ok(tray) => self.tray = Some(tray),
            Err(problem) if attempt < TRAY_ATTEMPTS => {
                bh_log::warn!("No tray icon at attempt {attempt}: {problem}.");
                let shared = Arc::clone(&self.shared);
                self.runtime.spawn(async move {
                    tokio::time::sleep(TRAY_RETRY).await;
                    let attempt = attempt + 1;
                    (shared.tell)(Event::MakeTray { attempt });
                });
            }
            // A second start of the app opens the window of this one, so it is still of use.
            Err(problem) => say(&texts, &Message::new(key::NO_ICON).with("reason", problem)),
        }
    }

    fn open(&mut self, target: &EventLoopWindowTarget<Event>, restart: bool) {
        if let Some(window) = &self.window {
            if restart {
                window.go_to_restart();
            }
            window.show();
        } else {
            let made = MainWindow::new(
                target,
                &self.shared,
                self.runtime.handle(),
                self.view_folder.clone(),
                self.tray.as_ref().and_then(Tray::area),
                restart,
            );
            match made {
                Ok(window) => self.window.insert(window).show(),
                Err(problem) => {
                    let message = Message::new(key::NO_WINDOW).with("reason", problem);
                    say(&self.shared.texts(), &message);
                    return;
                }
            }
        }
        self.attention.set(true);
    }

    fn hide(&self) {
        if let Some(window) = &self.window {
            window.hide();
        }
        self.attention.set(false);
    }

    fn open_log(&self) {
        let folder = bh_config::places(self.shared.service).log_folder;
        let texts = self.shared.texts();
        self.runtime.spawn_blocking(move || {
            if let Err(refusal) = actions::open_folder(&folder) {
                let mut message = Message::new(key::NO_LOG_FOLDER);
                message.values = refusal.error.values;
                say(&texts, &message);
            }
        });
    }

    /// Takes the icon away, which would otherwise stay until the mouse moves over it.
    fn end(&mut self) {
        self.window = None;
        self.tray = None;
        bh_log::info!("The tray app ends.");
        bh_log::flush();
    }
}

/// Tells the person and the log, without holding up the loop. One message at a time: what comes
/// while one is open is only logged.
fn say(texts: &Texts, message: &Message) {
    static IS_OPEN: AtomicBool = AtomicBool::new(false);
    bh_log::error!("{}", texts.in_english().say(message));
    if IS_OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    let sentence = texts.say(message);
    let shown = std::thread::Builder::new().spawn(move || {
        system::show_error(&sentence);
        IS_OPEN.store(false, Ordering::Release);
    });
    if shown.is_err() {
        IS_OPEN.store(false, Ordering::Release);
    }
}
