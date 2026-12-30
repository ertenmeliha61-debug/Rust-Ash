//! Files (`Ash.Type.File`).
//!
//! The `:file` type is meant for the arguments of actions: data layers can not store it. Any
//! [`FileSource`] can be used as a file.

use super::{AsType, StorageType, Type, TypeRef, TypeResult};
use crate::error::TypeError;
use crate::{Atom, Keyword, Value};
use parking_lot::Mutex;
use std::fmt;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Access to the contents of a file, wherever it is. Methods that return `None` are not supported by
/// the source.
pub trait FileSource: Send + Sync + 'static {
    fn open(&self) -> io::Result<Box<dyn Read + Send>>;
    /// The path of the file on disk.
    fn path(&self) -> Option<PathBuf> {
        None
    }
    fn filename(&self) -> Option<String> {
        None
    }
    /// The MIME type.
    fn content_type(&self) -> Option<String> {
        None
    }
}

/// A file as a value.
#[derive(Clone)]
pub struct File(pub Arc<dyn FileSource>);
impl File {
    pub fn new(source: impl FileSource) -> Self {
        File(Arc::new(source))
    }
    /// A file on disk. It does not have to exist until it is opened.
    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        File::new(path.into())
    }
    /// Wraps a reader. It can be opened once.
    pub fn from_reader(reader: impl Read + Send + 'static) -> Self {
        File::new(Reader(Mutex::new(Some(Box::new(reader)))))
    }
    /// A file in memory.
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Self {
        File::new(Bytes(bytes.into()))
    }
    pub fn open(&self) -> io::Result<Box<dyn Read + Send>> {
        self.0.open()
    }
    /// Reads the whole contents.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        let mut out = vec![];
        self.open()?.read_to_end(&mut out)?;
        Ok(out)
    }
    /// The path on disk, when there is one. Use [`File::open`] to read any file.
    pub fn path(&self) -> Option<PathBuf> {
        self.0.path()
    }
    pub fn filename(&self) -> Option<String> {
        self.0.filename()
    }
    pub fn content_type(&self) -> Option<String> {
        self.0.content_type()
    }
    pub(crate) fn address(&self) -> usize {
        Arc::as_ptr(&self.0) as *const () as usize
    }
}
impl fmt::Debug for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#Ash.Type.File<{:?}>", self.0.filename())
    }
}
impl From<File> for Value {
    fn from(file: File) -> Self {
        Value::File(Arc::new(file))
    }
}

impl FileSource for PathBuf {
    fn open(&self) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(std::fs::File::open(self)?))
    }
    fn path(&self) -> Option<PathBuf> {
        Some(self.clone())
    }
    fn filename(&self) -> Option<String> {
        file_name(self)
    }
}
fn file_name(path: &Path) -> Option<String> {
    path.file_name().map(|name| name.to_string_lossy().into_owned())
}

/// A file that was uploaded to a web server, and stored at `path` for now.
#[derive(Clone, Debug, PartialEq)]
pub struct Upload {
    pub path: PathBuf,
    /// The name given by the client.
    pub filename: String,
    pub content_type: Option<String>,
}
impl FileSource for Upload {
    fn open(&self) -> io::Result<Box<dyn Read + Send>> {
        self.path.open()
    }
    fn path(&self) -> Option<PathBuf> {
        Some(self.path.clone())
    }
    fn filename(&self) -> Option<String> {
        Some(self.filename.clone())
    }
    fn content_type(&self) -> Option<String> {
        self.content_type.clone()
    }
}

struct Reader(Mutex<Option<Box<dyn Read + Send>>>);
impl FileSource for Reader {
    fn open(&self) -> io::Result<Box<dyn Read + Send>> {
        self.0.lock().take().ok_or_else(|| io::Error::other("the file was already opened"))
    }
}
struct Bytes(Arc<[u8]>);
impl FileSource for Bytes {
    fn open(&self) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(Cursor::new(self.0.clone())))
    }
}

/// `:file`. Paths are not valid input, since clients could then read any file: use
/// [`File::from_path`].
pub struct FileType;

impl AsType for FileType {
    fn type_ref() -> TypeRef {
        TypeRef::Module(&FileType)
    }
}
impl Type for FileType {
    fn name(&self) -> Atom {
        crate::atom!("Ash.Type.File")
    }
    fn storage_type(&self, _constraints: &Keyword) -> StorageType {
        StorageType::Custom(crate::atom!("error"))
    }
    fn cast_input(&self, value: Value, _constraints: &Keyword) -> TypeResult {
        match &value {
            Value::Nil | Value::File(_) => Ok(value),
            Value::Opaque(opaque) => {
                let file = opaque.downcast_ref::<File>().cloned();
                let upload = || opaque.downcast_ref::<Upload>().cloned().map(File::new);
                file.or_else(upload).map(Value::from).ok_or(TypeError::Invalid)
            }
            _ => Err(TypeError::Invalid),
        }
    }
    fn cast_stored(&self, _value: Value, _constraints: &Keyword) -> TypeResult {
        Err(TypeError::Invalid)
    }
    fn dump_to_native(&self, _value: Value, _constraints: &Keyword) -> TypeResult {
        Err(TypeError::Invalid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn this_file() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/types/file.rs")
    }
    fn cast(value: impl Into<Value>) -> TypeResult {
        FileType.cast_input(value.into(), &Keyword::new())
    }

    #[test]
    fn paths_and_uploads() {
        let file = File::from_path(this_file());
        assert_eq!(file.path(), Some(this_file()));
        assert_eq!(file.filename().unwrap(), "file.rs");
        assert_eq!(file.content_type(), None);
        assert!(file.read().unwrap().starts_with(b"//! Files"));

        let upload = Upload {
            path: this_file(),
            filename: "upload.txt".into(),
            content_type: Some("text/plain".into()),
        };
        let Ok(Value::File(file)) = cast(Value::opaque(upload)) else { panic!("not a file") };
        assert_eq!(file.path(), Some(this_file()));
        assert_eq!(file.filename().unwrap(), "upload.txt");
        assert_eq!(file.content_type().unwrap(), "text/plain");
        assert!(file.open().is_ok());
        assert!(File::from_path("does/not/exist").open().is_err());
    }

    #[test]
    fn readers_and_bytes() {
        let file = File::from_reader(&b"contents"[..]);
        assert_eq!(file.path(), None);
        assert_eq!(file.filename(), None);
        assert_eq!(file.read().unwrap(), b"contents");
        assert!(file.open().is_err());
        let file = File::from_bytes(*b"contents");
        assert_eq!(file.read().unwrap(), file.read().unwrap());
    }

    #[test]
    fn casting() {
        let file = Value::from(File::from_path(this_file()));
        assert_eq!(cast(file.clone()), Ok(file.clone()));
        assert_eq!(cast(Value::Nil), Ok(Value::Nil));
        assert_eq!(cast("/etc/passwd"), Err(TypeError::Invalid));
        assert_eq!(FileType.dump_to_native(file, &Keyword::new()), Err(TypeError::Invalid));
    }
}
