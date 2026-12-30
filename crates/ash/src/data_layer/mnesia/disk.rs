//! Storage on disk: a snapshot of all tables, and a log of the transactions since.
//!
//! A transaction is one record of the log, with its length and a checksum. It is on disk before any
//! of it can be seen in memory. When the program ends while a record is written, the record is
//! incomplete, and is dropped by the next start. Once the log is long enough, a new snapshot is
//! written under a temporary name and then renamed, so there is always a complete one.

use super::codec::{Decoder, Encoder, checksum};
use super::store::{Key, Rows, Writes};
use crate::config::{LogLevel, log};
use crate::data_layer::memory::Row;
use crate::{AshError, Atom, Result};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where and how a store is kept on disk.
#[derive(Clone, Debug)]
pub struct DiskOptions {
    /// Created when it does not exist. Only one process can use it at a time.
    pub directory: PathBuf,
    /// Wait for the disk with every transaction. Without it, the last transactions can be lost when
    /// the operating system crashes, but not when only the program does.
    pub sync: bool,
    /// The size in bytes that the log has to reach before a new snapshot replaces it.
    pub max_log_size: u64,
}
impl DiskOptions {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        DiskOptions { directory: directory.into(), sync: true, max_log_size: 16 * 1024 * 1024 }
    }
}

/// Everything that is stored, by table.
pub(super) type Contents = BTreeMap<Atom, Rows>;

/// A change that is logged.
pub(super) enum Change<'a> {
    CreateTable(Atom),
    DeleteTable(Atom),
    Transaction(&'a Writes),
}

const CREATE_TABLE: u8 = 1;
const DELETE_TABLE: u8 = 2;
const PUT: u8 = 3;
const DELETE: u8 = 4;
/// The last record of a snapshot.
const END: u8 = 5;
const MAGIC: &[u8] = b"ash mnesia 1\n";
/// A new record of a snapshot is started when the last one has this size.
const CHUNK: usize = 1024 * 1024;

fn encode_row(encoder: &mut Encoder, table: Atom, key: &Key, row: Option<&Row>) -> Result<()> {
    encoder.byte(if row.is_some() { PUT } else { DELETE });
    encoder.atom(table);
    let encoded =
        encoder.values(key).and_then(|()| row.map_or(Ok(()), |row| encoder.fields(row.iter())));
    encoded.map_err(|kind| {
        AshError::unknown(format!("a value of the kind {} can not be stored on disk", kind.0))
    })
}
fn encode(change: &Change<'_>) -> Result<Vec<u8>> {
    let mut encoder = Encoder::default();
    match change {
        Change::CreateTable(name) => {
            encoder.byte(CREATE_TABLE);
            encoder.atom(*name);
        }
        Change::DeleteTable(name) => {
            encoder.byte(DELETE_TABLE);
            encoder.atom(*name);
        }
        Change::Transaction(writes) => {
            for (table, rows) in *writes {
                for (key, row) in rows {
                    encode_row(&mut encoder, *table, key, row.as_deref())?;
                }
            }
        }
    }
    Ok(encoder.0)
}
/// Applies the changes in a record. Returns whether it was the end of a snapshot, or `None` when the
/// record is damaged.
fn replay(record: &[u8], contents: &mut Contents) -> Option<bool> {
    let mut decoder = Decoder(record);
    while !decoder.is_empty() {
        match decoder.byte()? {
            CREATE_TABLE => {
                contents.entry(decoder.atom()?).or_default();
            }
            DELETE_TABLE => {
                contents.remove(&decoder.atom()?);
            }
            PUT => {
                let table = decoder.atom()?;
                let key = Arc::new(decoder.values()?);
                let row: Row = decoder.fields()?;
                contents.entry(table).or_default().insert(key, Arc::new(row));
            }
            DELETE => {
                let table = decoder.atom()?;
                let key = Arc::new(decoder.values()?);
                contents.entry(table).or_default().remove(&key);
            }
            END => return Some(true),
            _ => return None,
        }
    }
    Some(false)
}

fn frame(record: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(record.len() + 8);
    frame.extend_from_slice(&(record.len() as u32).to_le_bytes());
    frame.extend_from_slice(&checksum(record).to_le_bytes());
    frame.extend_from_slice(record);
    frame
}
/// Splits the first complete and undamaged record off.
fn next_record(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<4>()?;
    let (sum, rest) = rest.split_first_chunk::<4>()?;
    let (record, rest) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
    (checksum(record) == u32::from_le_bytes(*sum)).then_some((record, rest))
}

pub(super) struct Disk {
    options: DiskOptions,
    /// Snapshots are numbered. The log with the same number has the changes since the snapshot.
    generation: u64,
    log: File,
    length: u64,
    /// Writing failed in a way that leaves the state of the log unknown.
    broken: bool,
    _lock: File,
}

fn io_error(what: &str, path: &Path, error: io::Error) -> AshError {
    let message = format!("could not {what} {}: {error}", path.display());
    AshError::unknown(message).source(error)
}
fn snapshot_path(directory: &Path, generation: u64) -> PathBuf {
    directory.join(format!("snapshot-{generation:020}"))
}
fn log_path(directory: &Path, generation: u64) -> PathBuf {
    directory.join(format!("log-{generation:020}"))
}
/// Makes renamed, created and deleted files durable.
fn sync_directory(directory: &Path) -> io::Result<()> {
    if cfg!(unix) { File::open(directory)?.sync_all() } else { Ok(()) }
}

impl Disk {
    /// Opens a directory, and restores what was stored there.
    pub fn open(options: DiskOptions) -> Result<(Disk, Contents)> {
        let directory = options.directory.clone();
        let failed = |what: &'static str| {
            let directory = directory.clone();
            move |error| io_error(what, &directory, error)
        };
        fs::create_dir_all(&directory).map_err(failed("create"))?;
        let lock_path = directory.join("lock");
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(failed("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(AshError::unknown(format!(
                    "{} is used by another process",
                    directory.display()
                )));
            }
            Err(TryLockError::Error(error)) => return Err(failed("lock")(error)),
        }

        let mut names = vec![];
        for entry in fs::read_dir(&directory).map_err(failed("read"))? {
            names.push(entry.map_err(failed("read"))?.file_name());
        }
        let generation_of =
            |prefix: &str, name: &str| -> Option<u64> { name.strip_prefix(prefix)?.parse().ok() };
        let names: Vec<&str> = names.iter().filter_map(|name| name.to_str()).collect();
        let generation =
            names.iter().filter_map(|name| generation_of("snapshot-", name)).max().unwrap_or(0);
        // Left over from a snapshot that was not finished, or whose cleanup was not.
        for name in &names {
            let other = generation_of("snapshot-", name).or_else(|| generation_of("log-", name));
            if name.ends_with(".tmp") || other.is_some_and(|other| other != generation) {
                fs::remove_file(directory.join(name)).map_err(failed("clean up"))?;
            }
        }

        let mut contents = Contents::new();
        let snapshot = snapshot_path(&directory, generation);
        if snapshot.exists() {
            let bytes = fs::read(&snapshot).map_err(|e| io_error("read", &snapshot, e))?;
            read_snapshot(&bytes, &mut contents).ok_or_else(|| {
                AshError::unknown(format!("the snapshot {} is damaged", snapshot.display()))
            })?;
        }
        let path = log_path(&directory, generation);
        let (log, length) =
            open_log(&path, &mut contents).map_err(|e| io_error("read", &path, e))?;
        sync_directory(&directory).map_err(failed("sync"))?;
        Ok((Disk { options, generation, log, length, broken: false, _lock: lock }, contents))
    }

    /// Writes a change to the log. When this fails, the change did not happen.
    pub fn append(&mut self, change: &Change<'_>) -> Result<()> {
        if self.broken {
            return Err(AshError::unknown(format!(
                "an earlier write to {} failed, restart the store to go on",
                self.options.directory.display()
            )));
        }
        let frame = frame(&encode(change)?);
        let path = log_path(&self.options.directory, self.generation);
        if let Err(error) = self.log.write_all(&frame) {
            let undone = self
                .log
                .set_len(self.length)
                .and_then(|()| self.log.seek(SeekFrom::Start(self.length)));
            self.broken = undone.is_err();
            return Err(io_error("write to", &path, error));
        }
        if self.options.sync
            && let Err(error) = self.log.sync_data()
        {
            // The system may have dropped the data, so there is no way to know what is on disk.
            self.broken = true;
            return Err(io_error("write to", &path, error));
        }
        self.length += frame.len() as u64;
        Ok(())
    }
    pub fn needs_snapshot(&self) -> bool {
        self.length >= self.options.max_log_size && !self.broken
    }
    /// Replaces the snapshot and the log by a new snapshot.
    pub fn snapshot<'a>(
        &mut self,
        tables: impl IntoIterator<Item = (Atom, impl std::ops::Deref<Target = Rows> + 'a)>,
    ) -> Result<()> {
        let directory = &self.options.directory;
        let next = self.generation + 1;
        let path = snapshot_path(directory, next);
        let temporary = path.with_extension("tmp");
        let failed = |error| io_error("write", &path, error);

        let mut file = File::create(&temporary).map_err(failed)?;
        file.write_all(MAGIC).map_err(failed)?;
        let mut encoder = Encoder::default();
        for (name, rows) in tables {
            encoder.byte(CREATE_TABLE);
            encoder.atom(name);
            for (key, row) in rows.iter() {
                encode_row(&mut encoder, name, key, Some(row))?;
                if encoder.0.len() >= CHUNK {
                    file.write_all(&frame(&encoder.0)).map_err(failed)?;
                    encoder.0.clear();
                }
            }
        }
        encoder.byte(END);
        file.write_all(&frame(&encoder.0)).map_err(failed)?;
        file.sync_all().map_err(failed)?;
        drop(file);

        // From the rename on, the new snapshot counts, so nothing may go to the old log any more.
        let log = File::create(log_path(directory, next)).map_err(failed)?;
        fs::rename(&temporary, &path).map_err(failed)?;
        let previous = std::mem::replace(&mut self.generation, next);
        self.log = log;
        self.length = 0;
        sync_directory(directory).map_err(failed)?;
        for path in [snapshot_path(directory, previous), log_path(directory, previous)] {
            // What stays is removed by the next start.
            let _ = fs::remove_file(path);
        }
        Ok(())
    }
    pub fn flush(&mut self) -> Result<()> {
        let path = log_path(&self.options.directory, self.generation);
        self.log.sync_all().map_err(|error| io_error("write to", &path, error))
    }
}

fn read_snapshot(bytes: &[u8], contents: &mut Contents) -> Option<()> {
    let mut rest = bytes.strip_prefix(MAGIC)?;
    loop {
        let (record, after) = next_record(rest)?;
        if replay(record, contents)? {
            return Some(());
        }
        rest = after;
    }
}
/// Replays a log up to the first incomplete record, and removes the rest.
fn open_log(path: &Path, contents: &mut Contents) -> io::Result<(File, u64)> {
    let mut file =
        OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)?;
    let mut bytes = vec![];
    file.read_to_end(&mut bytes)?;
    let mut rest = &bytes[..];
    while let Some((record, after)) = next_record(rest) {
        if replay(record, contents).is_none() {
            break;
        }
        rest = after;
    }
    let length = (bytes.len() - rest.len()) as u64;
    if !rest.is_empty() {
        let message = format!(
            "{} ends with an incomplete transaction of {} bytes, which is dropped",
            path.display(),
            rest.len()
        );
        log(LogLevel::Warn, &message);
        file.set_len(length)?;
        file.sync_all()?;
    }
    file.seek(SeekFrom::Start(length))?;
    Ok((file, length))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Value;
    use parking_lot::RwLock;

    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            let name = format!("ash-disk-{}", crate::uuid::generate());
            Directory(std::env::temp_dir().join(name))
        }
        fn open(&self) -> (Disk, Contents) {
            Disk::open(DiskOptions::new(&self.0)).unwrap()
        }
        fn files(&self) -> Vec<String> {
            let entries = fs::read_dir(&self.0).unwrap();
            let mut names: Vec<String> =
                entries.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn table() -> Atom {
        Atom::new("things")
    }
    fn key(id: i64) -> Key {
        Arc::new(vec![id.into()])
    }
    fn row(name: &str) -> Arc<Row> {
        Arc::new(Row::from_iter([(Atom::new("name"), Value::str(name))]))
    }
    fn put(disk: &mut Disk, id: i64, name: &str) {
        let writes = BTreeMap::from([(key(id), Some(row(name)))]);
        disk.append(&Change::Transaction(&Writes::from([(table(), writes)]))).unwrap();
    }
    fn names(contents: &Contents) -> Vec<String> {
        let rows = contents.get(&table()).into_iter().flat_map(|rows| rows.values());
        rows.map(|row| row["name"].to_string()).collect()
    }

    #[test]
    fn changes_are_replayed() {
        let directory = Directory::new();
        let (mut disk, contents) = directory.open();
        assert!(contents.is_empty());
        disk.append(&Change::CreateTable(table())).unwrap();
        disk.append(&Change::CreateTable(Atom::new("other"))).unwrap();
        put(&mut disk, 1, "a");
        put(&mut disk, 2, "b");
        put(&mut disk, 1, "c");
        let delete = BTreeMap::from([(key(2), None)]);
        disk.append(&Change::Transaction(&Writes::from([(table(), delete)]))).unwrap();
        disk.append(&Change::DeleteTable(Atom::new("other"))).unwrap();
        drop(disk);
        let (_disk, contents) = directory.open();
        assert_eq!(contents.keys().collect::<Vec<_>>(), [&table()]);
        assert_eq!(names(&contents), ["c"]);
    }

    #[test]
    fn a_transaction_is_restored_completely_or_not_at_all() {
        let directory = Directory::new();
        let (mut disk, _) = directory.open();
        put(&mut disk, 1, "a");
        let complete = disk.length;
        put(&mut disk, 2, "b");
        let path = log_path(&directory.0, 0);
        drop(disk);
        let bytes = fs::read(&path).unwrap();
        for length in complete as usize..bytes.len() {
            fs::write(&path, &bytes[..length]).unwrap();
            let (mut disk, contents) = directory.open();
            assert_eq!(names(&contents), ["a"]);
            // The next transaction takes the place of the incomplete one.
            put(&mut disk, 3, "c");
            drop(disk);
            assert_eq!(names(&directory.open().1), ["a", "c"]);
        }
        let mut damaged = bytes.clone();
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&path, damaged).unwrap();
        assert_eq!(names(&directory.open().1), ["a"]);
    }

    #[test]
    fn snapshots_replace_the_log() {
        let directory = Directory::new();
        let (mut disk, mut contents) = directory.open();
        for id in 0..100 {
            put(&mut disk, id, "x");
            contents.entry(table()).or_default().insert(key(id), row("x"));
        }
        let tables: Vec<_> = contents.into_iter().map(|(n, rows)| (n, RwLock::new(rows))).collect();
        disk.snapshot(tables.iter().map(|(name, rows)| (*name, rows.read()))).unwrap();
        assert_eq!(disk.length, 0);
        put(&mut disk, 100, "y");
        drop(disk);
        let snapshot = format!("snapshot-{:020}", 1);
        assert_eq!(directory.files(), ["lock".into(), format!("log-{:020}", 1), snapshot.clone()]);
        assert_eq!(names(&directory.open().1).len(), 101);

        // What an interrupted snapshot leaves behind is ignored.
        fs::write(directory.0.join(format!("snapshot-{:020}.tmp", 2)), b"half").unwrap();
        fs::write(log_path(&directory.0, 2), b"").unwrap();
        assert_eq!(names(&directory.open().1).len(), 101);
        assert_eq!(directory.files().len(), 3);

        let path = directory.0.join(snapshot);
        let bytes = fs::read(&path).unwrap();
        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        let error = Disk::open(DiskOptions::new(&directory.0)).err().unwrap();
        assert!(error.message_text().ends_with("is damaged"));
    }

    #[test]
    fn a_directory_is_used_by_one_store_at_a_time() {
        let directory = Directory::new();
        let _disk = directory.open();
        let error = Disk::open(DiskOptions::new(&directory.0)).err().unwrap();
        assert!(error.message_text().ends_with("is used by another process"));
    }
}
