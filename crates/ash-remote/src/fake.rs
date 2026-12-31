use crate::{Answer, Remote};
use parking_lot::{Mutex, RwLock};
use serde_json::Value as Json;
use std::fmt;
use std::sync::Arc;
use ureq::http::HeaderMap;

/// A call that has reached a [`Fake`].
#[derive(Clone)]
pub struct Asked {
    /// `GET`, `POST`, ..
    pub method: String,
    /// The whole address, with the query.
    pub url: String,
    pub body: Vec<u8>,
    pub(crate) headers: HeaderMap,
}
impl Asked {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }
    /// The path without the query: `/charges`
    pub fn path(&self) -> &str {
        let start = self.url.find("://").map_or(0, |at| at + 3);
        let rest = &self.url[start..];
        let path = rest.find('/').map_or("/", |at| &rest[at..]);
        path.split('?').next().unwrap_or(path)
    }
    /// The content as JSON, or `null` when it is something else.
    pub fn json(&self) -> Json {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
}
impl fmt::Debug for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Asked({} {})", self.method, self.path())
    }
}

type Answers = Box<dyn Fn(&Asked) -> Answer + Send + Sync>;
struct Inner {
    name: String,
    answers: Answers,
    asked: Mutex<Vec<Asked>>,
}
static FAKES: RwLock<Vec<Arc<Inner>>> = RwLock::new(vec![]);

/// Answers all calls of a [`Remote`] until it is dropped, see [`Remote::fake`].
pub struct Fake(Arc<Inner>);
impl Fake {
    /// The calls so far.
    pub fn asked(&self) -> Vec<Asked> {
        self.0.asked.lock().clone()
    }
}
impl Drop for Fake {
    fn drop(&mut self) {
        FAKES.write().retain(|fake| !Arc::ptr_eq(fake, &self.0));
    }
}
impl fmt::Debug for Fake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fake({:?})", self.0.name)
    }
}

impl Remote {
    /// For tests: answers the calls of all remotes with this name, in the whole process, without a network.
    ///
    /// Everything else stays as it is: an [`Answer`] with the status 503 is tried again, and is an error in the
    /// end. Tests that run at the same time need different names.
    ///
    /// ```
    /// use ash_remote::{Answer, Remote};
    /// use serde_json::json;
    ///
    /// # fn main() -> ash::Result<()> {
    /// let weather = Remote::new("weather", "https://weather.example");
    /// let fake = Remote::fake("weather", |asked| match asked.path() {
    ///     "/seoul" => Answer::new(200).with_json(&json!({"degrees": 21})),
    ///     _ => Answer::new(404),
    /// });
    /// assert_eq!(weather.get("/seoul").send()?.json()?["degrees"], 21);
    /// assert_eq!(fake.asked().len(), 1);
    /// # Ok(())
    /// # }
    /// ```
    pub fn fake(name: &str, answers: impl Fn(&Asked) -> Answer + Send + Sync + 'static) -> Fake {
        let (name, answers) = (name.to_owned(), Box::new(answers));
        let fake = Arc::new(Inner { name, answers, asked: Mutex::default() });
        FAKES.write().push(fake.clone());
        Fake(fake)
    }
}
/// What a fake answers, if there is one. The last one wins.
pub(crate) fn answer(
    name: &str,
    asked: impl FnOnce() -> ash::Result<Asked>,
) -> Option<ash::Result<Answer>> {
    let fake = FAKES.read().iter().rfind(|fake| fake.name == name).cloned()?;
    Some(asked().map(|asked| {
        let answer = (fake.answers)(&asked);
        fake.asked.lock().push(asked);
        answer
    }))
}
