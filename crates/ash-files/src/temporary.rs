use ash::types::file::{File, FileSource};
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::path::PathBuf;

/// A file that is gone when nobody needs it any more.
#[derive(Debug)]
pub(crate) struct Temporary {
    path: PathBuf,
    pub filename: Option<String>,
    pub content_type: Option<String>,
}
impl Temporary {
    /// The second is for writing.
    pub fn new() -> io::Result<(Temporary, fs::File)> {
        let path = std::env::temp_dir().join(format!("ash-files-{}", uuid::Uuid::new_v4()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        // Others who use this computer can not read it.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&path)?;
        Ok((Temporary { path, filename: None, content_type: None }, file))
    }
    /// Keeps the content of a file that may only be opened once, but not more than `most` bytes of it.
    pub fn of(file: &File, most: u64) -> io::Result<File> {
        let (mut temporary, mut target) = Temporary::new()?;
        io::copy(&mut file.open()?.take(most), &mut target)?;
        temporary.filename = file.filename();
        temporary.content_type = file.content_type();
        Ok(File::new(temporary))
    }
}
impl FileSource for Temporary {
    fn open(&self) -> io::Result<Box<dyn Read + Send>> {
        self.path.open()
    }
    fn path(&self) -> Option<PathBuf> {
        Some(self.path.clone())
    }
    fn filename(&self) -> Option<String> {
        self.filename.clone()
    }
    fn content_type(&self) -> Option<String> {
        self.content_type.clone()
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        _ = fs::remove_file(&self.path);
    }
}
