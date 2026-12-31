use crate::answer::Reader;
use crate::public::NotPublic;
use crate::{Answer, Asked, Download, Remote, encode, fake};
use ash::{AshError, Result};
use base64::prelude::*;
use serde::Serialize;
use std::fmt;
use std::io::{self, Read};
use std::thread;
use std::time::{Duration, Instant};
use ureq::http::header::{CONTENT_LENGTH, HeaderMap, HeaderName, HeaderValue};
use ureq::{AsSendBody, SendBody, Timeout, http};

/// One call of a [`Remote`], which [`send`](Call::send) makes.
#[must_use = "a call does nothing until it is sent"]
pub struct Call<'a> {
    remote: &'a Remote,
    method: &'static str,
    url: Result<String>,
    headers: HeaderMap,
    content: Content<'a>,
    timeout: Duration,
    repeatable: bool,
    any_status: bool,
}
type Open<'a> = Box<dyn FnMut() -> io::Result<Box<dyn Read + 'a>> + 'a>;
enum Content<'a> {
    None,
    Bytes(Vec<u8>),
    /// How to open it, and its length.
    Stream(Open<'a>, u64),
}
/// Why there is no answer.
enum Trouble {
    /// The fault of the network or of the other system.
    Remote(String),
    /// The fault of this application or its users.
    Own(AshError),
}
type Reached = (Answer, Option<Reader>);

impl Remote {
    pub(crate) fn call(&self, method: &'static str, path: &str) -> Call<'_> {
        Call {
            remote: self,
            method,
            url: self.url(path),
            headers: HeaderMap::new(),
            content: Content::None,
            timeout: self.settings.timeout,
            repeatable: matches!(method, "GET" | "HEAD" | "PUT" | "DELETE"),
            any_status: false,
        }
    }
}
impl<'a> Call<'a> {
    /// Replaces the header. One that is not valid is an error when the call is sent.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        let pair =
            HeaderName::from_bytes(name.as_bytes()).ok().zip(HeaderValue::from_str(value).ok());
        match pair {
            Some((name, mut value)) => {
                value.set_sensitive(true);
                self.headers.insert(name, value);
            }
            None if self.url.is_ok() => {
                let message =
                    format!("the header `{}` or its value is not valid", name.escape_debug());
                self.url = Err(AshError::framework(message));
            }
            None => {}
        }
        self
    }
    /// `Authorization: Bearer ..`
    pub fn bearer(self, token: &str) -> Self {
        self.header("authorization", &format!("Bearer {token}"))
    }
    /// `Authorization: Basic ..`
    pub fn basic(self, user: &str, password: &str) -> Self {
        let both = BASE64_STANDARD.encode(format!("{user}:{password}"));
        self.header("authorization", &format!("Basic {both}"))
    }
    /// Adds a parameter to the query. It is encoded.
    pub fn query(mut self, name: &str, value: impl fmt::Display) -> Self {
        if let Ok(url) = &mut self.url {
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str(&format!("{}={}", encode(name), encode(&value.to_string())));
        }
        self
    }
    /// Sends the value as JSON.
    pub fn json(self, value: &(impl Serialize + ?Sized)) -> Result<Self> {
        let json = serde_json::to_vec(value).map_err(AshError::from_std)?;
        Ok(self.bytes("application/json", json))
    }
    /// Sends the pairs like a form of a page.
    pub fn form<N: AsRef<str>, V: AsRef<str>>(
        self,
        pairs: impl IntoIterator<Item = (N, V)>,
    ) -> Self {
        let pairs = pairs.into_iter();
        let pairs = pairs.map(|(name, value)| [encode(name.as_ref()), encode(value.as_ref())]);
        let form = pairs.map(|pair| pair.join("=")).collect::<Vec<_>>().join("&");
        self.bytes("application/x-www-form-urlencoded", form)
    }
    pub fn bytes(mut self, content_type: &str, bytes: impl Into<Vec<u8>>) -> Self {
        self.content = Content::Bytes(bytes.into());
        self.header("content-type", content_type)
    }
    /// Sends something that is read bit by bit. It is opened again for every try.
    ///
    /// ```no_run
    /// # use ash_remote::Remote;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let files = Remote::new("files", "https://files.example");
    /// use std::fs::{File, metadata};
    /// let length = metadata("movie.mp4")?.len();
    /// files.put("/movie.mp4").stream("video/mp4", length, || File::open("movie.mp4")).send()?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn stream<R: Read + 'a>(
        mut self,
        content_type: &str,
        length: u64,
        mut open: impl FnMut() -> io::Result<R> + 'a,
    ) -> Self {
        let open = move || open().map(|reader| Box::new(reader) as Box<dyn Read + 'a>);
        self.content = Content::Stream(Box::new(open), length);
        self.header("content-type", content_type)
    }
    /// Another time than the one of the [`Remote`](Remote::timeout).
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    /// Says that it does no harm when the call arrives twice, so that it can be [tried again](Remote::retries).
    pub fn repeatable(mut self) -> Self {
        self.repeatable = true;
        self
    }
    /// Sends an `Idempotency-Key`, which other systems use to do something only once. So it can be tried again.
    pub fn idempotency_key(self, key: &str) -> Self {
        self.header("idempotency-key", key)
    }
    /// Gives every answer back, whatever its status is.
    pub fn any_status(mut self) -> Self {
        self.any_status = true;
        self
    }

    /// Makes the call and reads the whole answer. Blocks until then.
    pub fn send(self) -> Result<Answer> {
        Ok(self.run(false)?.0)
    }
    /// Makes the call, and gives back the answer before its content is there, for large ones.
    pub fn open(self) -> Result<Download> {
        let (answer, reader) = self.run(true)?;
        let reader =
            reader.unwrap_or_else(|| Reader(Box::new(io::Cursor::new(answer.body.clone()))));
        Ok(Download { answer: Answer { body: vec![], ..answer }, reader })
    }

    fn run(mut self, open: bool) -> Result<Reached> {
        let url = self.url.clone()?;
        let Remote { name, settings, breaker, .. } = self.remote;
        breaker.enter(name, settings.pause)?;
        let result = self.tries(&url, open);
        let works = match &result {
            Ok((answer, _)) => answer.status < 500,
            Err(Trouble::Remote(_)) => false,
            Err(Trouble::Own(error)) => return Err(error.clone()),
        };
        breaker.report(works, settings.most_failures, settings.pause);
        match result {
            Ok(reached) if self.any_status || reached.0.is_success() => Ok(reached),
            Ok((answer, _)) => Err(self.refused(answer)),
            Err(Trouble::Remote(problem)) => Err(AshError::unavailable(problem)),
            Err(Trouble::Own(error)) => Err(error),
        }
    }
    fn refused(&self, answer: Answer) -> AshError {
        let (name, method, status) = (&self.remote.name, self.method, answer.status);
        let message = format!("`{name}` has answered {method} with the status {status}");
        let error = match status {
            300..400 => AshError::unknown(format!(
                "{message}, but redirects are not followed, see `Remote::redirects`"
            )),
            429 | 500.. => AshError::unavailable(message),
            _ => AshError::unknown(message),
        };
        error.source(answer)
    }

    fn tries(&mut self, url: &str, open: bool) -> Result<Reached, Trouble> {
        let start = Instant::now();
        let repeatable = self.repeatable || self.headers.contains_key("idempotency-key");
        let most = if repeatable { self.remote.settings.retries } else { 0 };
        let mut tries = 0;
        loop {
            let left = self.timeout.saturating_sub(start.elapsed());
            let result = self.reach(url, left, open);
            let wait = match &result {
                Ok((answer, _)) if matches!(answer.status, 429 | 502..=504) => answer.retry_after(),
                Err(Trouble::Remote(_)) => None,
                _ => return result,
            };
            let wait = wait.unwrap_or_default().max(pause(tries));
            if tries >= most || wait >= self.timeout.saturating_sub(start.elapsed()) {
                return result;
            }
            thread::sleep(wait);
            tries += 1;
        }
    }
    fn reach(&mut self, url: &str, left: Duration, open: bool) -> Result<Reached, Trouble> {
        let own = |error: io::Error| Trouble::Own(AshError::from_std(error));
        let method = self.method;
        let headers = self.headers.clone();
        let asked = || {
            let body = match &mut self.content {
                Content::None => vec![],
                Content::Bytes(bytes) => bytes.clone(),
                Content::Stream(open, _) => {
                    let mut bytes = vec![];
                    open()
                        .and_then(|mut reader| reader.read_to_end(&mut bytes))
                        .map_err(AshError::from_std)?;
                    bytes
                }
            };
            Ok(Asked {
                method: method.to_owned(),
                url: url.to_owned(),
                body,
                headers: headers.clone(),
            })
        };
        if let Some(answer) = fake::answer(&self.remote.name, asked) {
            return answer.map(|answer| (answer, None)).map_err(Trouble::Own);
        }

        let remote = self.remote;
        let mut request = http::Request::builder().method(method).uri(url);
        let head = |length: Option<u64>| {
            if let Some(to_send) = request.headers_mut() {
                to_send.extend(headers);
                to_send.extend(length.map(|length| (CONTENT_LENGTH, length.into())));
            }
            request
        };
        match &mut self.content {
            Content::None => remote.exchange(head(None).body(()), left, open),
            Content::Bytes(bytes) => {
                let request = head(Some(bytes.len() as u64)).body(&bytes[..]);
                remote.exchange(request, left, open)
            }
            Content::Stream(open_stream, length) => {
                let mut reader = open_stream().map_err(own)?;
                let request = head(Some(*length)).body(SendBody::from_reader(&mut reader));
                remote.exchange(request, left, open)
            }
        }
    }
}
impl Remote {
    fn exchange(
        &self,
        request: http::Result<http::Request<impl AsSendBody>>,
        left: Duration,
        open: bool,
    ) -> Result<Reached, Trouble> {
        let request = request.map_err(|_| Trouble::Own(self.bad_address("is not valid")))?;
        let agent = self.agent();
        let request = agent.configure_request(request);
        let request = match open {
            true => request
                .timeout_recv_response(Some(left))
                .timeout_per_read(Some(left))
                .timeout_per_write(Some(left))
                .build(),
            false => request.timeout_global(Some(left)).build(),
        };
        let (head, body) = agent.run(request).map_err(|error| self.trouble(error))?.into_parts();
        let mut answer =
            Answer { status: head.status.as_u16(), headers: head.headers, body: vec![] };
        if open && answer.is_success() {
            let reader = body.into_with_config().limit(u64::MAX).reader();
            return Ok((answer, Some(Reader(Box::new(reader)))));
        }
        let body = body.into_with_config().limit(self.settings.max_size);
        answer.body = body.read_to_vec().map_err(|error| self.trouble(error))?;
        Ok((answer, None))
    }

    /// Says what was wrong, without anything of the call, such as its address.
    fn trouble(&self, error: ureq::Error) -> Trouble {
        use ureq::Error;
        let name = &self.name;
        let problem = match error {
            Error::Other(error) if error.is::<NotPublic>() => {
                return Trouble::Own(self.bad_address("has to be public"));
            }
            Error::BodyExceedsLimit(most) => {
                return Trouble::Own(AshError::unavailable(format!(
                    "the answer of `{name}` has more than {most} bytes. If that is right, set \
                     `Remote::max_size`, or read it with `Call::open`"
                )));
            }
            Error::HostNotFound => "its host was not found".to_owned(),
            Error::Timeout(Timeout::Connect | Timeout::Resolve) => {
                "there was no connection in time".to_owned()
            }
            Error::Timeout(_) => "there was no answer in time".to_owned(),
            Error::Io(error) => error.kind().to_string(),
            Error::Rustls(error) => format!("TLS: {error}"),
            Error::Protocol(_) | Error::Http(_) => "its answer is not valid HTTP".to_owned(),
            Error::TooManyRedirects | Error::RedirectFailed => {
                "it redirects too often, or in a way that can not be followed".to_owned()
            }
            _ => "the connection has failed".to_owned(),
        };
        Trouble::Remote(format!("`{name}` can not be reached: {problem}"))
    }
}
impl fmt::Debug for Call<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Call({} {:?})", self.method, self.remote.name)
    }
}

/// 0.1 to 0.2 seconds, then twice as long each time, up to 5 to 10 seconds. The randomness keeps many clients from
/// coming back at the same moment.
fn pause(tries: u32) -> Duration {
    let most = Duration::from_millis(200) * 2_u32.pow(tries.min(6));
    most.min(Duration::from_secs(10)).mul_f64(rand::random_range(0.5..1.0))
}
