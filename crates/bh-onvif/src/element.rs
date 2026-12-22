//! For the services this crate has no reader of its own for: any call, and its answer as a tree of
//! plain values.

use crate::camera::Camera;
use crate::fault::Failure;
use crate::guard::check;
use crate::read::{Node, short, text, tree};
use crate::soap::{Question, Service};

/// One element of an answer. Text and values are cut to 4 KB.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    /// Without its namespace.
    pub name: String,
    /// Those without a namespace.
    pub attributes: Vec<(String, String)>,
    pub text: Option<String>,
    pub children: Vec<Element>,
}

impl Element {
    /// A document that came outside of a call, such as the answer to a search. `None`: it is no
    /// XML, or more than we read.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let text = check(bytes).ok()?;
        Some(Self::read(tree(&text).ok()?.root_element()))
    }

    /// How deep it goes has been checked before.
    fn read(node: Node<'_, '_>) -> Self {
        let plain = node.attributes().filter(|one| one.namespace().is_none());
        Self {
            name: node.tag_name().name().to_owned(),
            attributes: plain
                .map(|one| (one.name().to_owned(), short(one.value())))
                .collect(),
            text: text(node),
            children: node
                .children()
                .filter(|child| child.is_element())
                .map(Self::read)
                .collect(),
        }
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Self> {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// The text of the first child with this name.
    pub fn value<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        self.all(name).next()?.text.as_deref()
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(one, _)| one == name)?;
        Some(&found.1)
    }
}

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
