//! The icon in the tray and its menu.

use bh_model::service::ServiceKind;
use bh_node::spec;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::app::Event;
use crate::icon::{self, Picture, Shown};
use crate::place::Area;
use crate::state::Look;
use crate::system;
use crate::texts::{Message, Texts, key};

const OPEN: &str = "open";
const RESTART: &str = "restart";
const LOG: &str = "log";
const EXIT: &str = "exit";

pub(crate) struct Tray {
    icon: TrayIcon,
    /// The first line of the menu. On Linux the icon has no tooltip, so the sentence is here too.
    line: MenuItem,
    /// The other lines, each with the key of its text.
    items: [(MenuItem, &'static str); 4],
}

/// What icon and menu show, and in which language.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub(crate) service: ServiceKind,
    pub(crate) look: &'a Look,
    pub(crate) is_light: bool,
    pub(crate) texts: &'a Texts,
}

impl View<'_> {
    fn sentence(&self) -> String {
        self.look.sentence(self.service, self.texts)
    }

    fn icon(&self) -> Result<Icon, String> {
        let shown = Shown {
            state: self.look.state,
            service: self.service,
            role: self.look.role,
            is_light: self.is_light,
        };
        let Picture { rgba, side } = icon::tray(shown, system::tray_icon_side());
        Icon::from_rgba(rgba, side, side).map_err(|error| error.to_string())
    }
}

impl Tray {
    /// The error is what the system said.
    pub(crate) fn new(view: View<'_>) -> Result<Self, String> {
        let sentence = view.sentence();
        let line = MenuItem::new(menu_text(&sentence), false, None);
        let items = [
            (OPEN, key::OPEN),
            (RESTART, key::RESTART),
            (LOG, key::LOG),
            (EXIT, key::EXIT),
        ]
        .map(|(id, key)| {
            let text = view.texts.say(&Message::new(key));
            (MenuItem::with_id(id, menu_text(&text), true, None), key)
        });
        let [(open, _), (restart, _), (log, _), (exit, _)] = &items;
        let menu = Menu::new();
        menu.append_items(&[
            &line,
            &PredefinedMenuItem::separator(),
            open,
            restart,
            log,
            &PredefinedMenuItem::separator(),
            exit,
        ])
        .map_err(|error| error.to_string())?;
        let icon = TrayIconBuilder::new()
            .with_icon(view.icon()?)
            .with_tooltip(sentence)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self { icon, line, items })
    }

    pub(crate) fn show(&self, view: View<'_>) {
        let sentence = view.sentence();
        self.line.set_text(menu_text(&sentence));
        for (item, key) in &self.items {
            item.set_text(menu_text(&view.texts.say(&Message::new(key))));
        }
        let shown = view
            .icon()
            .and_then(|icon| self.icon.set_icon(Some(icon)).map_err(|e| e.to_string()))
            .and_then(|()| {
                self.icon
                    .set_tooltip(Some(sentence))
                    .map_err(|e| e.to_string())
            });
        if let Err(problem) = shown {
            bh_log::warn!("The tray icon could not be changed: {problem}.");
        }
    }

    /// Where the icon is, when the system tells.
    pub(crate) fn area(&self) -> Option<Area> {
        let rect = self.icon.rect()?;
        Some(Area {
            x: rect.position.x,
            y: rect.position.y,
            width: f64::from(rect.size.width),
            height: f64::from(rect.size.height),
        })
    }
}

/// In a menu a single `&` marks the letter that chooses the item.
fn menu_text(sentence: &str) -> String {
    sentence.replace('&', "&&")
}

/// Sends clicks on the icon and in the menu on as events of the app. Once per process.
pub(crate) fn listen(service: ServiceKind, tell: impl Fn(Event) + Clone + Send + Sync + 'static) {
    let clicked = tell.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            clicked(Event::Open { restart: false });
        }
    }));
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let id: &str = event.id().as_ref();
        match id {
            OPEN => tell(Event::Open { restart: false }),
            RESTART => tell(Event::Open { restart: true }),
            LOG => tell(Event::OpenLog),
            EXIT => tell(Event::Exit),
            other => bh_log::warn!("The menu of {} has no {other:?}.", spec(service).display),
        }
    })));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_marks_no_letter_in_the_menu() {
        assert_eq!(menu_text("A & B."), "A && B.");
    }
}
