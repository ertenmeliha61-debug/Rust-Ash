use crate::storage::{About, Info, Part, Storage, check_key, failed};
use ash::types::file::File;
use ash::{AshError, Result};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

/// Files in the memory of this process, for tests. Clones have the same files.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    files: Arc<Mutex<BTreeMap<String, Arc<[u8]>>>>,
}
impl Memory {
    pub fn new() -> Memory {
        Memory::default()
    }
    /// The keys of all files.
    pub fn keys(&self) -> Vec<String> {
        self.files.lock().keys().cloned().collect()
    }
    fn get(&self, key: &str) -> Result<Option<Arc<[u8]>>> {
        check_key(key)?;
        Ok(self.files.lock().get(key).cloned())
    }
}
impl Storage for Memory {
    fn put(&self, key: &str, file: &File, _: &About) -> Result<()> {
        check_key(key)?;
        let content = file.read().map_err(failed("reading a file"))?;
        self.files.lock().insert(key.to_owned(), content.into());
        Ok(())
    }
    fn open(&self, key: &str, part: Option<Part>) -> Result<Option<Box<dyn Read + Send>>> {
        let Some(content) = self.get(key)? else { return Ok(None) };
        let part = part.unwrap_or(Part { first: 0, last: u64::MAX - 1 });
        let mut content = Cursor::new(content);
        content.set_position(part.first);
        Ok(Some(Box::new(content.take(part.size()))))
    }
    fn info(&self, key: &str) -> Result<Option<Info>> {
        Ok(self.get(key)?.map(|content| Info { size: content.len() as u64 }))
    }
    fn copy(&self, from: &str, to: &str, _: &str) -> Result<()> {
        check_key(to)?;
        let missing = || AshError::unavailable("a file to copy is not there");
        let content = self.get(from)?.ok_or_else(missing)?;
        self.files.lock().insert(to.to_owned(), content);
        Ok(())
    }
    fn remove(&self, key: &str) -> Result<()> {
        check_key(key)?;
        self.files.lock().remove(key);
        Ok(())
    }
    fn check(&self) -> Result<()> {
        Ok(())
    }
}
