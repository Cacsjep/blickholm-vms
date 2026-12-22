//! The window: a web view that shows the page of the product and nothing else.

use std::path::PathBuf;
use std::sync::Arc;

use bh_model::service::ServiceKind;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Icon, Window, WindowBuilder};
use tokio::runtime::Handle;
use wry::http::Request;
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder};

use crate::app::Event;
use crate::icon::{self, Picture};
use crate::place::{Area, beside};
use crate::protocol::{PAGE, SCHEME, Shared, answer, is_own_page};
use crate::system;
use crate::texts::{Message, Texts, key};

/// Also when the page still shows the address with `#restart` from the last time.
const TO_RESTART: &str = "location.hash = ''; location.hash = 'restart';";

/// The fields are dropped in this order: the web view before the window it lies in.
pub(crate) struct MainWindow {
    view: WebView,
    window: Window,
    _context: WebContext,
}

impl MainWindow {
    /// Makes the window, still hidden. `folder` is where the web view keeps its files, `icon` is
    /// where the tray icon is. The error is what the system said.
    pub(crate) fn new(
        target: &EventLoopWindowTarget<Event>,
        shared: &Arc<Shared>,
        runtime: &Handle,
        folder: PathBuf,
        icon: Option<Area>,
        restart: bool,
    ) -> Result<Self, String> {
        let builder = WindowBuilder::new()
            .with_title(title(shared.service, &shared.texts()))
            .with_window_icon(window_icon(SMALL_ICON))
            .with_inner_size(LogicalSize::new(420.0, 640.0))
            .with_min_inner_size(LogicalSize::new(320.0, 400.0))
            .with_visible(false);
        let window = system::with_taskbar_icon(builder, window_icon(LARGE_ICON))
            .build(target)
            .map_err(|error| error.to_string())?;
        if let Some(icon) = icon {
            put_beside(target, &window, icon);
        }

        let page = if restart {
            format!("{PAGE}#restart")
        } else {
            PAGE.to_owned()
        };
        let mut context = WebContext::new(Some(folder));
        let (shared, runtime) = (Arc::clone(shared), runtime.clone());
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_asynchronous_custom_protocol(
                SCHEME.to_owned(),
                move |_, request: Request<Vec<u8>>, responder| {
                    let shared = Arc::clone(&shared);
                    runtime.spawn(async move {
                        let (head, body) = request.into_parts();
                        let answer = answer(&shared, &head.method, &head.uri, body).await;
                        responder.respond(answer.into_response());
                    });
                },
            )
            .with_navigation_handler(|url| {
                let is_own = is_own_page(&url);
                if !is_own {
                    bh_log::warn!("The page tried to go to {}.", bh_log::scrub(&url));
                }
                is_own
            })
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            // Without a handler a file that is dropped on the window would be opened in it.
            .with_drag_drop_handler(|_| true)
            .with_devtools(cfg!(debug_assertions))
            .with_url(page);
        let view = system::build_view(builder, &window).map_err(|error| error.to_string())?;
        Ok(Self {
            view,
            window,
            _context: context,
        })
    }

    /// Shows the window in front of the others.
    pub(crate) fn show(&self) {
        self.logged(self.view.set_visible(true));
        self.window.set_visible(true);
        self.window.set_minimized(false);
        self.window.set_focus();
    }

    pub(crate) fn hide(&self) {
        self.window.set_visible(false);
        // So that the page knows that nobody looks.
        self.logged(self.view.set_visible(false));
    }

    /// Another language was chosen.
    pub(crate) fn set_title(&self, service: ServiceKind, texts: &Texts) {
        self.window.set_title(&title(service, texts));
    }

    /// Opens the panel that asks before the service is restarted.
    pub(crate) fn go_to_restart(&self) {
        self.logged(self.view.evaluate_script(TO_RESTART));
    }

    fn logged(&self, done: wry::Result<()>) {
        if let Err(error) = done {
            bh_log::warn!("The web view of the window refused: {error}.");
        }
    }
}

/// In pixels: in the title bar, and in the taskbar and the switcher. The system scales them.
const SMALL_ICON: u32 = 32;
const LARGE_ICON: u32 = 64;

/// Without an icon the window is still of use, so a failure is only logged.
fn window_icon(side: u32) -> Option<Icon> {
    let Picture { rgba, side } = icon::window(side);
    Icon::from_rgba(rgba, side, side)
        .inspect_err(|error| bh_log::warn!("The icon of the window could not be made: {error}."))
        .ok()
}

fn title(service: ServiceKind, texts: &Texts) -> String {
    texts.say(&Message::new(match service {
        ServiceKind::Management => key::MANAGEMENT_WINDOW,
        ServiceKind::Recording => key::RECORDING_WINDOW,
    }))
}

fn put_beside(target: &EventLoopWindowTarget<Event>, window: &Window, icon: Area) {
    let Some(screen) = target.monitor_from_point(icon.x, icon.y) else {
        return;
    };
    let (at, size) = (screen.position(), screen.size());
    let screen = Area {
        x: f64::from(at.x),
        y: f64::from(at.y),
        width: f64::from(size.width),
        height: f64::from(size.height),
    };
    let size = window.outer_size();
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    let (x, y) = beside(icon, width, height, screen);
    window.set_outer_position(PhysicalPosition::new(x, y));
}
