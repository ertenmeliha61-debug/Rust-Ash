//! Where files are.

use ash::types::file::File;
use ash::{AshError, Result};
use parking_lot::RwLock;
use std::io::{self, Read};
use std::sync::Arc;
use std::time::Duration;

/// A place for files. All calls block.
///
/// A key is the name of a file, such as `product/photo/0b6c.png`. [`check_key`] says which keys are valid, and every
/// storage refuses the others. A file never changes: another content has another key.
pub trait Storage: Send + Sync + 'static {
    /// Stores a file. Nobody ever sees a part of it.
    fn put(&self, key: &str, file: &File, about: &About) -> Result<()>;
    /// Reads a file, or a part of it. `None` when there is no such file.
    fn open(&self, key: &str, part: Option<Part>) -> Result<Option<Box<dyn Read + Send>>>;
    /// `None` when there is no such file.
    fn info(&self, key: &str) -> Result<Option<Info>>;
    /// Copies a file to another key, without a way through this program when that is possible.
    fn copy(&self, from: &str, to: &str, content_type: &str) -> Result<()>;
    /// Removes a file. That there is none is no error.
    fn remove(&self, key: &str) -> Result<()>;
    /// An address where everybody who knows it can read the file for some time. `None` when the storage has no server
    /// of its own. Then the routes of [`FileApi`](crate::FileApi) do it.
    fn link(&self, key: &str, link: &Link) -> Result<Option<String>> {
        let _ = (key, link);
        Ok(None)
    }
    /// Where a client can send a file of exactly this size and type. `None` as in [`Storage::link`].
    fn upload_link(
        &self,
        key: &str,
        time: Duration,
        size: u64,
        content_type: &str,
    ) -> Result<Option<UploadLink>> {
        let _ = (key, time, size, content_type);
        Ok(None)
    }
    /// Whether the storage can be used, for a health check.
    fn check(&self) -> Result<()>;
}

/// What is known about a file that is stored.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub size: u64,
    pub content_type: String,
    /// In hexadecimal digits.
    pub sha256: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub size: u64,
}
/// The positions of the first and the last byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub first: u64,
    pub last: u64,
}
impl Part {
    pub fn size(self) -> u64 {
        self.last.saturating_add(1).saturating_sub(self.first)
    }
}
/// How a file is shown to whoever follows a link.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// How long it works.
    pub time: Duration,
    pub content_type: String,
    /// The value of `Content-Disposition`.
    pub disposition: String,
}
/// Where to send a file to.
#[derive(Clone, Debug, PartialEq)]
pub struct UploadLink {
    pub method: &'static str,
    pub url: String,
    /// The headers that the request needs.
    pub headers: Vec<(&'static str, String)>,
}

static STORAGE: RwLock<Option<Arc<dyn Storage>>> = RwLock::new(None);

/// Says where the files of this process are. Call it when the program starts.
pub fn set_storage(storage: impl Storage) {
    *STORAGE.write() = Some(Arc::new(storage));
}
/// The storage of this process.
pub fn storage() -> Result<Arc<dyn Storage>> {
    STORAGE.read().clone().ok_or_else(|| {
        AshError::framework(
            "there is no place for files. Call `ash_files::set_storage(Disk::new(\"uploads\"))` when the \
             program starts",
        )
    })
}

/// Refuses keys that could mean something else in a file system or an address. Valid ones are parts of letters, digits,
/// `-`, `_` and `.`, with `/` in between. No part begins with a `.`.
pub fn check_key(key: &str) -> Result<()> {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    let is_valid =
        |part: &str| !part.is_empty() && !part.starts_with('.') && part.bytes().all(is_plain);
    match key.len() <= 512 && key.split('/').all(is_valid) {
        true => Ok(()),
        false => Err(AshError::invalid_argument("key", "is not a valid key of a file")),
    }
}
/// What to say when a disk or connection does not work. The reason is only for the log.
pub(crate) fn failed(doing: &str) -> impl FnOnce(io::Error) -> AshError {
    let doing = doing.to_owned();
    move |error| AshError::unavailable(format!("{doing} has failed: {error}"))
}
