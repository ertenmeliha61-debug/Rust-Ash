use crate::storage::{About, Info, Part, Storage, check_key, failed};
use crate::ticket::{TICKET_TIME, WAITING};
use ash::types::file::File;
use ash::{AshError, Result};
use std::fs;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Files in a folder of this computer. The folder is made when it is needed.
///
/// Nothing outside of it is ever read or written: keys have no `..`, and symbolic links inside of it are refused. All
/// servers of an application need the same folder.
#[derive(Clone, Debug)]
pub struct Disk {
    folder: PathBuf,
}
impl Disk {
    pub fn new(folder: impl Into<PathBuf>) -> Disk {
        Disk { folder: folder.into() }
    }

    /// Removes files that clients have sent for an action that they did not call within a day, and gives back how many
    /// these were. Call it once a day, for example from a job. In S3, a rule of the bucket for `waiting/` does this.
    pub fn remove_waiting(&self) -> Result<usize> {
        let reading = || failed("reading a folder");
        let Some(files) = if_there(fs::read_dir(self.folder.join(WAITING)))? else { return Ok(0) };
        let mut count = 0;
        for file in files {
            let file = file.map_err(reading())?;
            let Some(about) = if_there(file.metadata())? else { continue };
            let age = about.modified().map_err(reading())?.elapsed().unwrap_or_default();
            if about.is_file() && age > TICKET_TIME {
                if_there(fs::remove_file(file.path()))?;
                count += 1;
            }
        }
        Ok(count)
    }

    /// Where the file with a key is. With `make`, the folders on the way are made.
    fn place(&self, key: &str, make: bool) -> Result<PathBuf> {
        check_key(key)?;
        let reading = || failed("reading a folder");
        let mut path = self.folder.clone();
        if make {
            fs::create_dir_all(&path).map_err(failed("making a folder"))?;
        }
        let mut parts = key.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            let kind = match fs::symlink_metadata(&path) {
                Ok(about) => about.file_type(),
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    if make && parts.peek().is_some() {
                        make_folder(&path).map_err(failed("making a folder"))?;
                    }
                    continue;
                }
                Err(error) => return Err(reading()(error)),
            };
            let is_expected = if parts.peek().is_some() { kind.is_dir() } else { kind.is_file() };
            if !is_expected {
                return Err(AshError::unavailable("a file has something else in its place"));
            }
        }
        Ok(path)
    }
    /// Writes a file under another name first, so that nobody finds a part of it.
    fn write(&self, key: &str, write: impl FnOnce(&Path) -> io::Result<()>) -> Result<()> {
        let path = self.place(key, true)?;
        // No key can have a name like this.
        let unfinished = path.with_file_name(format!(".{}", uuid::Uuid::new_v4()));
        let written = write(&unfinished).and_then(|()| fs::rename(&unfinished, &path));
        written.map_err(|error| {
            _ = fs::remove_file(&unfinished);
            failed("writing a file")(error)
        })
    }
}
/// Another thread can be faster.
fn make_folder(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}
/// `None` when it does not exist.
fn if_there<T>(result: io::Result<T>) -> Result<Option<T>> {
    match result {
        Ok(result) => Ok(Some(result)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failed("reading a file")(error)),
    }
}

impl Storage for Disk {
    fn put(&self, key: &str, file: &File, about: &About) -> Result<()> {
        self.write(key, |path| {
            let mut target = fs::File::create_new(path)?;
            let written = io::copy(&mut file.open()?, &mut target)?;
            if written != about.size {
                return Err(io::Error::other("its size has changed in the meantime"));
            }
            target.sync_all()
        })
    }
    fn open(&self, key: &str, part: Option<Part>) -> Result<Option<Box<dyn Read + Send>>> {
        let Some(mut file) = if_there(fs::File::open(self.place(key, false)?))? else {
            return Ok(None);
        };
        Ok(Some(match part {
            Some(part) => {
                file.seek(SeekFrom::Start(part.first)).map_err(failed("reading a file"))?;
                Box::new(file.take(part.size()))
            }
            None => Box::new(file),
        }))
    }
    fn info(&self, key: &str) -> Result<Option<Info>> {
        let about = if_there(fs::symlink_metadata(self.place(key, false)?))?;
        Ok(about.map(|about| Info { size: about.len() }))
    }
    fn copy(&self, from: &str, to: &str, _: &str) -> Result<()> {
        let from = self.place(from, false)?;
        self.write(to, |path| fs::copy(&from, path).map(|_| ()))
    }
    fn remove(&self, key: &str) -> Result<()> {
        if_there(fs::remove_file(self.place(key, false)?)).map(|_| ())
    }
    fn check(&self) -> Result<()> {
        let key = format!("check-{}", uuid::Uuid::new_v4());
        self.write(&key, |path| fs::write(path, b"ok"))?;
        self.remove(&key)
    }
}
