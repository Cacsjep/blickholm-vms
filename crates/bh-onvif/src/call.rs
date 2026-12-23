//! For the services without a reader of their own: any call, and its answer as a tree of plain
//! values.

use crate::camera::Camera;
use crate::element::Element;
use crate::fault::Failure;
use crate::soap::{Question, Service};

impl Camera {
    /// Whether the camera named an address for the service.
    pub fn has(&self, service: Service) -> bool {
        self.place(&Question::new(service, "", String::new()))
            .is_ok()
    }

    /// Asks anything. `inside` is XML made with `element`: the prefix `q` is that of the service,
    /// `tt` that of ONVIF's shared types. `right` is the level a user needs for it.
    pub async fn call(
        &self,
        service: Service,
        name: &'static str,
        inside: String,
        right: &'static str,
    ) -> Result<Element, Failure> {
        let question = Question::new(service, name, inside).needs(right);
        self.ask(&question, |answer| Ok(Element::read(answer)))
            .await
    }
}
