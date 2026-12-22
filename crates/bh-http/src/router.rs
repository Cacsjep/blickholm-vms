//! The table of routes: which one a request means, whether its caller may use it, and running
//! its handler.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use bh_model::user::User;
use hyper::HeaderMap;
use tokio::task::{JoinError, JoinSet};

use crate::access::{Access, Caller, Verdict, verdict};
use crate::files::{Folder, Wanted};
use crate::path::{Pattern, segments};
use crate::request::{Method, Request};
use crate::response::Response;
use crate::session::{SESSION_COOKIE, cookie};
use crate::ws::{Room, SocketRoute};

pub(crate) type Running<T = Response> = Pin<Box<dyn Future<Output = T> + Send>>;
pub(crate) type Handler = Arc<dyn Fn(Request) -> Running + Send + Sync>;
type Authenticator = Arc<dyn Fn(String) -> Running<Option<User>> + Send + Sync>;
/// The `{name}` segments of a path with what stood there.
pub(crate) type Values = Vec<(String, String)>;

/// One line of the route table, for a check or a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDescription {
    /// The method.
    pub method: Method,
    /// The path as it was declared, with its `{name}` segments; for the files of a folder the
    /// prefix and a `*`.
    pub path: String,
    /// Who may call it.
    pub access: Access,
    /// What it does, in one sentence.
    pub sentence: String,
}

pub(crate) struct Route {
    description: RouteDescription,
    pattern: Pattern,
    work: Work,
}

/// What a route does with a request that may use it.
pub(crate) enum Work {
    Answer(Handler),
    Socket(SocketRoute),
}

/// The routes of a service, built once at its start and then shared by its channels.
#[derive(Default)]
pub struct Router {
    routes: Vec<Route>,
    folders: Vec<Folder>,
    authenticator: Option<Authenticator>,
    sockets: Room,
}

impl Router {
    /// A router without routes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a route. The path is made of literal segments and `{name}` segments; where two
    /// routes fit a request, the one with a literal segment further left is taken. The handler
    /// is an async function or closure from [`Request`] to [`Response`] or to
    /// `Result<Response, Response>`. It is stopped at its next `.await` when the caller goes
    /// away or the time limit of the request passes.
    ///
    /// # Panics
    ///
    /// When the path is not well formed or the same route is there already: a mistake in the
    /// program, which shows at its first start.
    pub fn route<F, Fut>(
        &mut self,
        method: Method,
        path: &str,
        access: Access,
        sentence: &str,
        handler: F,
    ) -> &mut Self
    where
        F: Fn(Request) -> Fut + Send + Sync + 'static,
        Fut: Future + Send + 'static,
        Fut::Output: Into<Response>,
    {
        let handler: Handler = Arc::new(move |request: Request| -> Running {
            let running = handler(request);
            Box::pin(async move { Into::<Response>::into(running.await) })
        });
        let description = RouteDescription {
            method,
            path: path.to_owned(),
            access,
            sentence: sentence.to_owned(),
        };
        self.add(description, Work::Answer(handler));
        self
    }

    /// Says who is signed in: `f` is given the value of the cookie [`SESSION_COOKIE`] and answers
    /// the user of that session. It runs for every request over the network to a route that
    /// carries the cookie, within the time limit of the request. Without an authenticator nobody
    /// is signed in.
    pub fn authenticator<F, Fut>(&mut self, f: F) -> &mut Self
    where
        F: Fn(String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Option<User>> + Send + 'static,
    {
        self.authenticator = Some(Arc::new(move |token: String| -> Running<Option<User>> {
            Box::pin(f(token))
        }));
        self
    }

    /// Answers a GET of what no route takes under `url_prefix` with the files of a folder; a
    /// folder in it answers its `index.html`. Everybody may read them ([`Access::Open`]).
    ///
    /// # Panics
    ///
    /// When the prefix is not a path of plain names, see [`Router::route`].
    pub fn files(&mut self, url_prefix: &str, folder: PathBuf) -> &mut Self {
        match Folder::new(url_prefix, folder) {
            Some(folder) => self.folders.push(folder),
            None => panic!("The prefix {url_prefix} for files is not valid."),
        }
        self
    }

    pub(crate) fn add(&mut self, description: RouteDescription, work: Work) {
        let RouteDescription { method, path, .. } = &description;
        let pattern = match Pattern::parse(path) {
            Ok(pattern) => pattern,
            Err(reason) => panic!("The route {method} {path} is not valid: {reason}."),
        };
        let twice = self
            .routes
            .iter()
            .any(|known| known.description.method == *method && known.pattern.same_paths(&pattern));
        assert!(!twice, "The route {method} {path} is declared twice.");
        self.routes.push(Route {
            description,
            pattern,
            work,
        });
    }

    /// Every route in the order it was added, then one line for each folder of files.
    pub fn describe(&self) -> Vec<RouteDescription> {
        self.routes
            .iter()
            .map(|route| route.description.clone())
            .chain(self.folders.iter().map(|folder| RouteDescription {
                method: Method::Get,
                path: folder.shown(),
                access: Access::Open,
                sentence: "Sends the files of the page.".to_owned(),
            }))
            .collect()
    }

    pub(crate) fn sockets(&self) -> &Room {
        &self.sockets
    }

    /// The file a request means, for a path that no route takes. `method` is its text, because a
    /// HEAD is answered too: `hyper` leaves the body out.
    pub(crate) fn file(&self, method: &str, path: &str) -> Option<Wanted> {
        if !matches!(method, "GET" | "HEAD") {
            return None;
        }
        let path = segments(path)?;
        self.folders
            .iter()
            .filter_map(|folder| Some((folder.prefix_len(), folder.wanted(&path)?)))
            .max_by_key(|(length, _)| *length)
            .map(|(_, wanted)| wanted)
    }

    /// Who is signed in, going by the cookie of the request.
    pub(crate) async fn user(&self, caller: &Caller, headers: &HeaderMap) -> Option<User> {
        let (Caller::Network { .. }, Some(ask)) = (caller, &self.authenticator) else {
            return None;
        };
        let token = cookie(headers, SESSION_COOKIE).filter(|token| !token.is_empty())?;
        match contained(ask(token.to_owned())).await {
            Ok(user) => user,
            Err(reason) => {
                bh_log::error!("Finding out who is signed in failed: {reason}");
                None
            }
        }
    }

    /// The route a request means and its `{name}` values, or the finished refusal. `method` is
    /// `None` for one that no route can have.
    pub(crate) fn find(
        &self,
        method: Option<Method>,
        path: &str,
        caller: &Caller,
    ) -> Result<(&Route, Values), Response> {
        let Some(path) = segments(path) else {
            return Err(Response::error(
                400,
                "http.bad_path",
                "The path of the request is not valid.",
            ));
        };
        let fitting: Vec<(&Route, Values)> = self
            .routes
            .iter()
            .filter(|route| verdict(route.description.access, caller) != Verdict::Hidden)
            .filter_map(|route| Some((route, route.pattern.matches(&path)?)))
            .collect();
        if fitting.is_empty() {
            return Err(not_found());
        }

        let mut methods: Vec<Method> = fitting
            .iter()
            .map(|(route, _)| route.description.method)
            .collect();
        let best = fitting
            .into_iter()
            .filter(|(route, _)| Some(route.description.method) == method)
            .max_by_key(|(route, _)| route.pattern.rank());
        let Some((route, values)) = best else {
            methods.sort_unstable();
            methods.dedup();
            let names: Vec<String> = methods.iter().map(Method::to_string).collect();
            return Err(Response::method_not_allowed(names.join(", ")));
        };

        match verdict(route.description.access, caller) {
            Verdict::Allowed => Ok((route, values)),
            Verdict::Hidden => Err(not_found()),
            Verdict::NeedsCertificate => Err(Response::error(
                403,
                "http.certificate_needed",
                "This is for other Blickholm servers only: the caller must show its certificate.",
            )),
            Verdict::NeedsAdministrator => Err(Response::error(
                403,
                "http.administrator_needed",
                "Only an administrator of this computer may do this: start the program as \
                 administrator and try again.",
            )),
        }
    }
}

impl Route {
    pub(crate) fn method(&self) -> Method {
        self.description.method
    }

    pub(crate) fn access(&self) -> Access {
        self.description.access
    }

    pub(crate) fn work(&self) -> &Work {
        &self.work
    }

    /// Runs the handler of this route in a task of its own, so that a panic ends there and
    /// becomes a 500.
    pub(crate) async fn run(&self, handler: &Handler, request: Request) -> Response {
        let handler = Arc::clone(handler);
        let reason = match contained(async move { handler(request).await }).await {
            Ok(answer) => return answer,
            Err(reason) => reason,
        };
        let RouteDescription { method, path, .. } = &self.description;
        bh_log::error!("The handler of {method} {path} failed: {reason}");
        Response::error(
            500,
            "http.handler_failed",
            "The service failed while it answered this request: see the log of the service.",
        )
    }
}

/// Runs this in a task of its own. The error says how it panicked.
pub(crate) async fn contained<T: Send + 'static>(
    work: impl Future<Output = T> + Send + 'static,
) -> Result<T, String> {
    // A set, because dropping it stops the task: the caller is gone or the time is up.
    let mut task = JoinSet::new();
    task.spawn(work);
    match task.join_next().await {
        Some(Ok(done)) => Ok(done),
        Some(Err(ended)) => Err(panic_text(ended)),
        None => Err("its task was lost".to_owned()),
    }
}

fn not_found() -> Response {
    Response::error(404, "http.not_found", "There is nothing at this path.")
}

fn panic_text(ended: JoinError) -> String {
    let Ok(payload) = ended.try_into_panic() else {
        return "its task was stopped".to_owned();
    };
    let text = if let Some(text) = payload.downcast_ref::<&str>() {
        *text
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.as_str()
    } else {
        "a panic without a text"
    };
    text.chars().take(1000).collect()
}

#[cfg(test)]
mod tests {
    use bh_model::id::UserId;

    use super::*;

    const USER: Caller = Caller::Local { admin: false };

    async fn nothing(_: Request) -> Response {
        Response::empty()
    }

    fn router() -> Router {
        let mut router = Router::new();
        router
            .route(Method::Get, "/a/{id}", Access::Open, "One.", nothing)
            .route(Method::Get, "/a/new", Access::Open, "New.", nothing)
            .route(Method::Post, "/a/{id}", Access::Open, "Post.", nothing)
            .route(Method::Delete, "/a/{id}", Access::Peer, "Peer.", nothing)
            .route(
                Method::Get,
                "/admin",
                Access::LocalAdmin,
                "Admin.",
                |_| async { Ok::<_, Response>(Response::empty()) },
            );
        router
    }

    fn network() -> Caller {
        Caller::Network {
            addr: ([192, 0, 2, 1], 1).into(),
            fingerprint: None,
        }
    }

    fn refusal(method: Option<Method>, path: &str, caller: &Caller) -> Response {
        match router().find(method, path, caller) {
            Ok((route, _)) => panic!("found {:?}", route.description),
            Err(refusal) => refusal,
        }
    }

    #[test]
    fn the_most_literal_route_is_taken() {
        let router = router();
        for (path, sentence) in [("/a/new", "New."), ("/a/7", "One.")] {
            let Ok((route, _)) = router.find(Some(Method::Get), path, &USER) else {
                panic!("{path} was not found");
            };
            assert_eq!(route.description.sentence, sentence);
        }
        // A literal path with another method does not hide the route that has it.
        assert!(router.find(Some(Method::Post), "/a/new", &USER).is_ok());
    }

    #[test]
    fn refusals_have_their_status() {
        let get = Some(Method::Get);
        assert_eq!(refusal(get, "/b", &USER).status(), 404);
        assert_eq!(refusal(get, "/a/%zz", &USER).status(), 400);
        assert_eq!(refusal(get, "/admin", &USER).status(), 403);
        assert_eq!(refusal(get, "/admin", &network()).status(), 404);
        assert_eq!(
            refusal(Some(Method::Delete), "/a/7", &network()).status(),
            403
        );
    }

    #[test]
    fn a_wrong_method_names_only_what_this_caller_can_see() {
        let allow = |caller: &Caller| {
            let sent = refusal(None, "/a/new", caller).into_http();
            assert_eq!(sent.status().as_u16(), 405);
            sent.headers()
                .get("allow")
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(allow(&USER), "GET, POST");
        assert_eq!(allow(&network()), "GET, POST, DELETE");
        assert_eq!(refusal(None, "/admin", &network()).status(), 404);
    }

    #[test]
    fn the_table_is_described() {
        let table = router().describe();
        assert_eq!(table.len(), 5);
        let admin = table.last().unwrap();
        assert_eq!(
            (admin.path.as_str(), admin.access),
            ("/admin", Access::LocalAdmin)
        );
    }

    #[test]
    fn a_user_route_is_not_there_on_the_local_channel() {
        let mut router = Router::new();
        router.route(Method::Get, "/me", Access::User, "Me.", nothing);
        let get = Some(Method::Get);
        assert!(router.find(get, "/me", &network()).is_ok());
        let refusal = router.find(get, "/me", &USER).err().unwrap();
        assert_eq!(refusal.status(), 404);
    }

    #[tokio::test]
    async fn the_authenticator_is_asked_with_the_cookie() {
        let mut headers = HeaderMap::new();
        headers.insert("cookie", "bh_session=good".parse().unwrap());
        let mut router = Router::new();
        assert_eq!(router.user(&network(), &headers).await, None);
        router.authenticator(|token| async move {
            assert_ne!(token, "broken");
            (token == "good").then(user)
        });
        assert_eq!(router.user(&network(), &headers).await, Some(user()));
        assert_eq!(router.user(&USER, &headers).await, None);
        for other in [
            "bh_session=bad",
            "bh_session=",
            "bh_session=broken",
            "a=good",
        ] {
            headers.insert("cookie", other.parse().unwrap());
            assert_eq!(router.user(&network(), &headers).await, None, "{other}");
        }
    }

    fn user() -> User {
        User {
            id: UserId::parse("0f8fad5b-d9cb-469f-a165-70867728950e").unwrap(),
            name: "one".to_owned(),
        }
    }

    #[test]
    fn files_are_one_line_and_the_longest_prefix_is_taken() {
        let mut router = router();
        router
            .files("/", PathBuf::from("all"))
            .files("/ui", PathBuf::from("ui"));
        let table = router.describe();
        let paths: Vec<&str> = table.iter().map(|line| line.path.as_str()).collect();
        assert_eq!(paths.get(5..), Some(&["/*", "/ui/*"][..]));

        let expected = |prefix: &str, folder: &str| {
            let folder = Folder::new(prefix, PathBuf::from(folder)).unwrap();
            folder.wanted(&segments("/ui/a.js").unwrap())
        };
        assert_eq!(router.file("GET", "/ui/a.js"), expected("/ui", "ui"));
        assert_eq!(router.file("HEAD", "/ui/a.js"), expected("/ui", "ui"));
        assert_eq!(router.file("POST", "/ui/a.js"), None);
        assert!(router.file("GET", "/a.js").is_some());
    }

    #[test]
    #[should_panic(expected = "for files is not valid")]
    fn a_wrong_prefix_is_refused() {
        router().files("ui", PathBuf::new());
    }

    #[test]
    #[should_panic(expected = "declared twice")]
    fn the_same_route_twice_is_refused() {
        router().route(Method::Get, "/a/{other}", Access::Local, "Again.", nothing);
    }

    #[test]
    #[should_panic(expected = "is not valid")]
    fn a_wrong_path_is_refused() {
        router().route(Method::Get, "a", Access::Local, "Wrong.", nothing);
    }
}
