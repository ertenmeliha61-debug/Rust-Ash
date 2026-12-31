//! What rust-analyzer knows about the code, when somebody has asked it: `rust-analyzer scip .` writes `index.scip`.
//!
//! The file says for every name in the code where its definition is, so nothing has to be guessed: not the type of a
//! variable, and not which of two functions with the same name is meant. Its format is described by `scip.proto` in
//! <https://github.com/sourcegraph/scip>, and only the few fields that matter here are read.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

/// A larger file is not read. The index of a project with a million names has about 100 MB.
const MAX_BYTES: u64 = 1 << 30;

pub(super) struct Index {
    documents: Vec<Document>,
    /// The documents by their canonical paths.
    paths: HashMap<PathBuf, usize>,
    /// Where the definitions of the symbols are, by the number of the symbol.
    places: Vec<Place>,
    written: SystemTime,
    /// What was read already: nothing for files that the index does not know, or that were changed.
    texts: RefCell<HashMap<PathBuf, Option<Rc<Text>>>>,
}
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Target {
    /// A definition in the indexed project: canonical path, 1-based line of the name of the definition.
    Here { file: PathBuf, line: u32 },
    /// Defined in another crate that is not in the index (std, dependencies).
    Elsewhere,
}

struct Document {
    /// Nothing when the file is not there anymore.
    path: Option<PathBuf>,
    encoding: Encoding,
    /// In the order of the text.
    occurrences: Vec<Occurrence>,
}
/// A name in the code. Lines and columns begin at 0, as in the file.
struct Occurrence {
    line: u32,
    start: u32,
    end: u32,
    symbol: usize,
    is_definition: bool,
}
/// What a column counts.
#[derive(Clone, Copy)]
enum Encoding {
    Utf8,
    Utf16,
    Utf32,
}
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Part of the project, but nothing says where. That is so for what `#[derive(Clone)]` and other macros make.
    Unknown,
    Here {
        document: usize,
        line: u32,
    },
    /// Several definitions have the same symbol. rust-analyzer does that for items inside of functions.
    Several,
    Elsewhere,
}
struct Text {
    document: usize,
    text: String,
}

impl Index {
    /// Nothing when the file is not there or is not an index.
    pub fn read(path: &Path) -> Option<Index> {
        let about = std::fs::metadata(path).ok()?;
        if !about.is_file() || about.len() > MAX_BYTES {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        Self::decode(&bytes, path.canonicalize().ok()?.parent()?, about.modified().ok()?)
    }
    /// `folder` is where the index is.
    fn decode(bytes: &[u8], folder: &Path, written: SystemTime) -> Option<Index> {
        let mut root = None;
        let mut names = vec![];
        let mut documents = vec![];
        let mut symbols = Symbols::default();
        for field in Fields(bytes) {
            match field? {
                (1, Value::Bytes(metadata)) => root = Some(project_root(metadata)?),
                (2, Value::Bytes(document)) => {
                    let (name, document) = symbols.document(document, documents.len())?;
                    names.push(name);
                    documents.push(document);
                }
                _ => {}
            }
        }
        let root = root?;
        // The index is in the folder of the project, which can have been moved or copied since. With `--output` it
        // is somewhere else, and then only the index knows the folder.
        let is_here = names.iter().all(|name| folder.join(name).is_file());
        let root = if is_here { folder } else { Path::new(root) };
        let mut paths = HashMap::new();
        for (number, (name, document)) in names.iter().zip(&mut documents).enumerate() {
            document.path = root.join(name).canonicalize().ok();
            paths.extend(document.path.clone().map(|path| (path, number)));
        }
        let texts = RefCell::default();
        Some(Index { documents, paths, places: symbols.places(), written, texts })
    }

    /// What a name in a file refers to. `line` is 1-based, `column` 0-based in characters (as `proc_macro2` gives it),
    /// or `None` when it is not known; then the name has to be unambiguous in this line.
    ///
    /// Nothing when the index does not say it, or when one of the two files was changed after the index was written,
    /// because the positions are wrong then.
    pub fn target(
        &self,
        file: &Path,
        line: u32,
        column: Option<usize>,
        name: &str,
    ) -> Option<Target> {
        let text = self.text(file)?;
        let document = &self.documents[text.document];
        let line = line.checked_sub(1)?;
        let code = text.text.lines().nth(line as usize)?;
        let name = plain(name);
        let first = document.occurrences.partition_point(|occurrence| occurrence.line < line);
        let of_line =
            document.occurrences[first..].iter().take_while(|occurrence| occurrence.line == line);
        // `finish` for `use a::settle as finish`, so the name of the symbol does not help.
        let mut found: Vec<(usize, &Occurrence)> = of_line
            .filter_map(|occurrence| {
                let start = document.encoding.offset(code, occurrence.start)?;
                let end = document.encoding.offset(code, occurrence.end)?;
                (plain(code.get(start..end)?) == name).then_some((start, occurrence))
            })
            .collect();
        match column {
            Some(column) => {
                let (at, _) = code.char_indices().nth(column)?;
                found.retain(|(start, _)| *start == at);
            }
            None => {
                // A call that the index does not know can be the one that is meant.
                if calls(code, name).any(|call| found.iter().all(|(start, _)| *start != call)) {
                    return None;
                }
                // In `let price = price()?` the variable is not what the function is asked for.
                if found.iter().any(|(_, occurrence)| !occurrence.is_definition) {
                    found.retain(|(_, occurrence)| !occurrence.is_definition);
                }
            }
        }
        let mut places = found.iter().map(|(_, occurrence)| self.places[occurrence.symbol]);
        let place = places.next()?;
        // Two calls of std are both somewhere else, no matter what they are.
        if places.any(|other| other != place) {
            return None;
        }
        match place {
            Place::Here { document, line } => {
                let file = self.documents[document].path.clone()?;
                self.is_current(&file).then_some(Target::Here { file, line: line.checked_add(1)? })
            }
            Place::Elsewhere => Some(Target::Elsewhere),
            Place::Unknown | Place::Several => None,
        }
    }
    fn text(&self, file: &Path) -> Option<Rc<Text>> {
        if let Some(text) = self.texts.borrow().get(file) {
            return text.clone();
        }
        let read = || {
            let path = file.canonicalize().ok()?;
            let document = *self.paths.get(&path)?;
            let text = self.is_current(&path).then(|| std::fs::read_to_string(&path).ok())??;
            Some(Rc::new(Text { document, text }))
        };
        let text = read();
        self.texts.borrow_mut().insert(file.to_owned(), text.clone());
        text
    }
    /// Whether a file is still as it was when the index was written.
    fn is_current(&self, path: &Path) -> bool {
        let changed = std::fs::metadata(path).and_then(|file| file.modified());
        changed.is_ok_and(|changed| changed <= self.written)
    }
}

impl Encoding {
    /// The position in a line in bytes, for a column of the index.
    fn offset(self, line: &str, column: u32) -> Option<usize> {
        let column = column as usize;
        let units = |char: char| match self {
            Encoding::Utf8 => char.len_utf8(),
            Encoding::Utf16 => char.len_utf16(),
            Encoding::Utf32 => 1,
        };
        let mut passed = 0;
        for (offset, char) in line.char_indices() {
            if passed >= column {
                return (passed == column).then_some(offset);
            }
            passed += units(char);
        }
        (passed == column).then_some(line.len())
    }
}
/// A name without the mark of `r#type`.
fn plain(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}
/// Where a line calls something with this name, in bytes. Other places are not looked for, because the name of an
/// action or a comment can have the same word in it: `action :pay, :integer { run |_, _| pay() }`.
fn calls<'a>(line: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    let is_part = |char: char| char.is_alphanumeric() || char == '_';
    line.match_indices(name).map(|(at, _)| at).filter(move |at| {
        let rest = &line[at + name.len()..];
        !line[..*at].ends_with(is_part)
            && (rest.trim_start().starts_with('(') || rest.starts_with("::<"))
    })
}

/// The symbols of an index, while it is read. They are only compared, so their texts are not kept.
#[derive(Default)]
struct Symbols<'a> {
    numbers: HashMap<&'a [u8], usize>,
    places: Vec<Place>,
    /// The packages that something is defined in.
    packages: HashSet<&'a [u8]>,
}
impl<'a> Symbols<'a> {
    /// The path of a document in the project, and what is in it.
    fn document(&mut self, bytes: &'a [u8], number: usize) -> Option<(&'a str, Document)> {
        let mut path = None;
        let mut encoding = Encoding::Utf8;
        let mut occurrences = vec![];
        // `local 4` is something else in every document.
        let mut locals = HashMap::new();
        for field in Fields(bytes) {
            match field? {
                (1, Value::Bytes(text)) => path = Some(std::str::from_utf8(text).ok()?),
                (2, Value::Bytes(occurrence)) => {
                    let read = self.occurrence(occurrence, number, &mut locals)?;
                    occurrences.extend(read);
                }
                // rust-analyzer writes 1, for UTF-8. Nothing is taken for the same.
                (6, Value::Number(2)) => encoding = Encoding::Utf16,
                (6, Value::Number(3)) => encoding = Encoding::Utf32,
                _ => {}
            }
        }
        occurrences.sort_by_key(|occurrence| (occurrence.line, occurrence.start));
        Some((path?, Document { path: None, encoding, occurrences }))
    }
    /// The inner `None` is for one that is not a single name, such as the whole file for `mod checkout`.
    fn occurrence(
        &mut self,
        bytes: &'a [u8],
        document: usize,
        locals: &mut HashMap<&'a [u8], usize>,
    ) -> Option<Option<Occurrence>> {
        let mut symbol: &[u8] = &[];
        let mut roles = 0;
        // `line, start, end` or `line, start, last line, end`
        let mut range = Range::default();
        let mut named_range = None;
        for field in Fields(bytes) {
            match field? {
                (1, Value::Bytes(mut packed)) => {
                    while !packed.is_empty() {
                        range.push(number(&mut packed)?);
                    }
                }
                (1, Value::Number(number)) => range.push(number),
                (2, Value::Bytes(text)) => symbol = text,
                (3, Value::Number(number)) => roles = number,
                // The new way to write the same, which counts when there are both. rust-analyzer does not use it yet.
                (kind @ (8 | 9), Value::Bytes(named)) => {
                    let count = if kind == 8 { 3 } else { 4 };
                    let range = named_range.insert(Range { count, ..Range::default() });
                    for field in Fields(named) {
                        if let (at @ 1..=4, Value::Number(number)) = field? {
                            range.numbers[at as usize - 1] = number;
                        }
                    }
                }
                _ => {}
            }
        }
        if symbol.is_empty() {
            return Some(None);
        }
        let is_local = symbol.starts_with(b"local ");
        let numbers = if is_local { locals } else { &mut self.numbers };
        let symbol_number = *numbers.entry(symbol).or_insert(self.places.len());
        if symbol_number == self.places.len() {
            self.places.push(Place::Unknown);
        }
        let Some((line, last, start, end)) = named_range.unwrap_or(range).read() else {
            return Some(None);
        };
        let is_definition = roles & 1 == 1;
        if is_definition {
            if !is_local {
                self.packages.insert(package(symbol));
            }
            let here = Place::Here { document, line };
            let place = &mut self.places[symbol_number];
            *place = if *place == Place::Unknown || *place == here { here } else { Place::Several };
        }
        let occurrence = Occurrence { line, start, end, symbol: symbol_number, is_definition };
        Some((line == last).then_some(occurrence))
    }
    fn places(mut self) -> Vec<Place> {
        for (symbol, number) in self.numbers {
            let place = &mut self.places[number];
            if *place == Place::Unknown && !self.packages.contains(package(symbol)) {
                *place = Place::Elsewhere;
            }
        }
        self.places
    }
}
/// `rust-analyzer cargo shop 0.1.0` of `rust-analyzer cargo shop 0.1.0 lib/checkout/pay().`
fn package(symbol: &[u8]) -> &[u8] {
    let mut spaces = 0;
    let mut at = 0;
    while at < symbol.len() {
        // A space that is part of a name is written twice.
        match (symbol[at], symbol.get(at + 1)) {
            (b' ', Some(b' ')) => at += 1,
            (b' ', _) => spaces += 1,
            _ => {}
        }
        if spaces == 4 {
            return &symbol[..at];
        }
        at += 1;
    }
    symbol
}
/// `/home/me/shop` of the metadata, which has `file:///home/me/shop`.
fn project_root(metadata: &[u8]) -> Option<&str> {
    for field in Fields(metadata) {
        if let (3, Value::Bytes(root)) = field? {
            let root = std::str::from_utf8(root).ok()?;
            return Some(root.strip_prefix("file://").unwrap_or(root));
        }
    }
    None
}

#[derive(Default)]
struct Range {
    numbers: [u64; 4],
    count: usize,
}
impl Range {
    fn push(&mut self, number: u64) {
        if let Some(place) = self.numbers.get_mut(self.count) {
            *place = number;
        }
        self.count += 1;
    }
    /// The first and the last line, and the columns where it starts and ends.
    fn read(&self) -> Option<(u32, u32, u32, u32)> {
        let [line, start, third, fourth] = self.numbers.map(|number| u32::try_from(number).ok());
        match self.count {
            3 => Some((line?, line?, start?, third?)),
            4 => Some((line?, third?, start?, fourth?)),
            _ => None,
        }
    }
}

/// The fields of a message of Protocol Buffers with their numbers. The last one is `None` when the bytes are not
/// such a message, or when a part of it is missing because it is still being written.
struct Fields<'a>(&'a [u8]);
enum Value<'a> {
    Number(u64),
    /// A text, a message, or a list of numbers.
    Bytes(&'a [u8]),
    /// Eight or four bytes, which nothing here needs.
    Fixed,
}
impl<'a> Iterator for Fields<'a> {
    type Item = Option<(u64, Value<'a>)>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let field = self.field();
        if field.is_none() {
            self.0 = &[];
        }
        Some(field)
    }
}
impl<'a> Fields<'a> {
    fn field(&mut self) -> Option<(u64, Value<'a>)> {
        let key = number(&mut self.0)?;
        let value = match key & 7 {
            0 => Value::Number(number(&mut self.0)?),
            1 => self.take(8).map(|_| Value::Fixed)?,
            2 => {
                let length = number(&mut self.0)?;
                Value::Bytes(self.take(length)?)
            }
            5 => self.take(4).map(|_| Value::Fixed)?,
            _ => return None,
        };
        Some((key >> 3, value))
    }
    fn take(&mut self, length: u64) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(usize::try_from(length).ok()?)?;
        self.0 = rest;
        Some(taken)
    }
}
/// A number with seven bits in every byte, the lowest ones first. The last byte does not have the eighth bit.
fn number(bytes: &mut &[u8]) -> Option<u64> {
    let mut number = 0;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = bytes.split_first()?;
        *bytes = rest;
        number |= u64::from(byte & 127) << shift;
        if *byte < 128 {
            return Some(number);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The crate in `tests/index`, and what rust-analyzer wrote about it. A checkout gives all files the time at which
    /// it was made, so the index is said to be from later here.
    fn shop() -> (Index, PathBuf) {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/index").canonicalize();
        let folder = folder.unwrap();
        let bytes = std::fs::read(folder.join("index.scip")).unwrap();
        let later = SystemTime::now() + Duration::from_secs(60);
        (Index::decode(&bytes, &folder, later).unwrap(), folder)
    }
    /// The only line of a file that has this in it.
    fn line(file: &Path, code: &str) -> u32 {
        let text = std::fs::read_to_string(file).unwrap();
        let found: Vec<usize> = (1..)
            .zip(text.lines())
            .filter_map(|(number, line)| line.contains(code).then_some(number))
            .collect();
        assert_eq!(found.len(), 1, "{code} in {found:?}");
        found[0] as u32
    }
    /// The code of the definition that a name in a line refers to.
    fn found(file: &str, code: &str, column: Option<usize>, name: &str) -> String {
        let (index, folder) = shop();
        let file = folder.join(file);
        match index.target(&file, line(&file, code), column, name) {
            Some(Target::Here { file, line }) => {
                let text = std::fs::read_to_string(&file).unwrap();
                let name = file.file_stem().unwrap().to_str().unwrap();
                let code = text.lines().nth(line as usize - 1).unwrap().trim();
                format!("{name}:{line} {}", code.trim_end_matches(" {"))
            }
            Some(Target::Elsewhere) => "elsewhere".to_owned(),
            None => "nothing".to_owned(),
        }
    }

    const TAKE_OF_TILL: &str = "till:10 pub fn take(&self) -> u32";
    const TAKE_OF_DESK: &str = "till:30 pub fn take(&self) -> u32";

    #[test]
    fn finds_methods_by_the_type_of_what_they_are_called_on() {
        assert_eq!(found("src/lib.rs", "drawer.take()", None, "take"), TAKE_OF_TILL);
        assert_eq!(found("src/lib.rs", "given.take()", None, "take"), TAKE_OF_TILL);
        assert_eq!(found("src/lib.rs", "sum += desk.till.take()", None, "take"), TAKE_OF_TILL);
        assert_eq!(found("src/lib.rs", "new_till().take()", None, "take"), TAKE_OF_TILL);
        assert_eq!(found("src/lib.rs", "sum += TILL.take()", None, "take"), TAKE_OF_TILL);
        assert_eq!(
            found("src/lib.rs", "purse.give()", None, "give"),
            "till:4 fn give(&self) -> u32;"
        );
        // Both types have a `close`.
        assert_eq!(
            found("src/till.rs", "        self.close()", None, "close"),
            "till:13 fn close(&self) -> u32"
        );
        assert_eq!(
            found("src/till.rs", "self.till.take() + self.close()", None, "close"),
            "till:33 fn close(&self) -> u32"
        );
    }
    #[test]
    fn finds_functions_that_were_imported() {
        assert_eq!(found("src/lib.rs", "sum += pay()", None, "pay"), "a:3 pub fn pay() -> u32");
        assert_eq!(
            found("src/lib.rs", "sum += finish()", None, "finish"),
            "a:6 pub fn settle() -> u32"
        );
        // The variable is defined there, and the function is used.
        assert_eq!(found("src/lib.rs", "let pay = pay()", None, "pay"), "a:3 pub fn pay() -> u32");
    }
    #[test]
    fn knows_what_is_not_part_of_the_project() {
        assert_eq!(found("src/lib.rs", "\"돈\".is_empty()", None, "is_empty"), "elsewhere");
        // `#[derive(Clone)]` makes the function. It is part of the project, but there is no code of it.
        assert_eq!(found("src/lib.rs", "TILL.clone()", None, "clone"), "nothing");
        assert_eq!(found("src/lib.rs", "TILL.clone()", None, "take"), TAKE_OF_TILL);
    }
    #[test]
    fn needs_the_column_when_a_line_has_the_same_name_twice() {
        let code = "sum += u32::from(\"💰\".is_empty()) + desk.take() + TILL.take();";
        assert_eq!(found("src/lib.rs", code, None, "take"), "nothing");
        // Characters, not bytes: there is an emoji before both.
        let column = |before: &str| {
            Some(4 + code.split_once(before).unwrap().0.chars().count() + before.chars().count())
        };
        assert_eq!(found("src/lib.rs", code, column("desk."), "take"), TAKE_OF_DESK);
        assert_eq!(found("src/lib.rs", code, column("TILL."), "take"), TAKE_OF_TILL);
        assert_eq!(found("src/lib.rs", code, column("TILL"), "take"), "nothing");
        assert_eq!(found("src/lib.rs", code, Some(500), "take"), "nothing");
    }
    #[test]
    fn says_nothing_about_code_in_macros_that_it_does_not_know() {
        // What is given to a macro is known, and what the macro itself calls is not.
        assert_eq!(found("src/lib.rs", "twice!(TILL.take())", None, "take"), TAKE_OF_TILL);
        assert_eq!(found("src/lib.rs", "$till.take() + pay()", None, "pay"), "nothing");
        // Only the second call is in the index, and nobody said which one is meant.
        let code = "ignored!(TILL.take()) + desk.take()";
        assert_eq!(found("src/lib.rs", code, None, "take"), "nothing");
        assert_eq!(found("src/lib.rs", code, Some(40), "take"), TAKE_OF_DESK);
    }
    #[test]
    fn leaves_out_files_that_were_changed_since() {
        let folder = std::env::temp_dir().join(format!("ash-studio-index-{}", std::process::id()));
        let shop = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/index");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        let [source, a, till, scip] = ["src/lib.rs", "src/a.rs", "src/till.rs", "index.scip"]
            .map(|name| (shop.join(name), folder.join(name)))
            .map(|(from, to)| {
                std::fs::write(&to, std::fs::read(from).unwrap()).map(|()| to).unwrap()
            });
        let now = SystemTime::now();
        let set = |path: &Path, time| {
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_modified(time).unwrap();
        };
        set(&scip, now);
        for path in [&source, &till] {
            set(path, now - Duration::from_secs(5));
        }
        set(&a, now + Duration::from_secs(5));
        let ask = |code: &str, name: &str| {
            Index::read(&scip).unwrap().target(&source, line(&source, code), None, name)
        };
        // The project was copied, so its files are not where the index says.
        let till = till.canonicalize().unwrap();
        assert_eq!(ask("drawer.take()", "take"), Some(Target::Here { file: till, line: 10 }));
        // The file with the definition is newer than the index, and then the one with the call.
        assert_eq!(ask("sum += pay()", "pay"), None);
        set(&source, now + Duration::from_secs(5));
        assert_eq!(ask("drawer.take()", "take"), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    fn message(fields: &[(u8, &[u8])]) -> Vec<u8> {
        let field = |(number, bytes): &(u8, &[u8])| {
            [&[number << 3 | 2, u8::try_from(bytes.len()).unwrap()], *bytes].concat()
        };
        fields.iter().flat_map(field).collect()
    }
    #[test]
    fn reads_what_other_versions_write() {
        let symbol = b"rust-analyzer cargo shop 0.1.0 lib/pay().";
        let root = message(&[(3, b"file:///nowhere")]);
        // Line 1 with the columns 4 to 7 as a list, as single numbers, and as a message
        let list = message(&[(1, &[1, 4, 7]), (2, symbol)]);
        let single = [&[1 << 3, 1, 1 << 3, 4, 1 << 3, 7], &*message(&[(2, symbol)])].concat();
        let named =
            message(&[(8, &[1 << 3, 1, 2 << 3, 4, 3 << 3, 7]), (1, &[9, 9, 9]), (2, symbol)]);
        // Unknown fields with four and with eight bytes
        let other =
            [&[15 << 3 | 5, 0, 0, 0, 0, 15 << 3 | 1, 0, 0, 0, 0, 0, 0, 0, 0], &*list].concat();
        for occurrence in [&list, &single, &named, &other] {
            let document = [&message(&[(1, b"a.rs"), (2, occurrence)])[..], &[6 << 3, 2]].concat();
            let bytes = message(&[(1, &root), (2, &document)]);
            let index = Index::decode(&bytes, Path::new("/nowhere"), SystemTime::now()).unwrap();
            let [Occurrence { line: 1, start: 4, end: 7, .. }] = index.documents[0].occurrences[..]
            else {
                panic!("{occurrence:?}")
            };
            assert!(matches!(index.documents[0].encoding, Encoding::Utf16));
        }
        assert_eq!(Encoding::Utf8.offset("💰돈pay", 7), Some(7));
        assert_eq!(Encoding::Utf16.offset("💰돈pay", 3), Some(7));
        assert_eq!(Encoding::Utf32.offset("💰돈pay", 2), Some(7));
        assert_eq!(Encoding::Utf8.offset("💰돈pay", 5), None);
    }
    #[test]
    fn is_not_confused_by_files_that_are_no_index() {
        let (_, folder) = shop();
        let decode = |bytes: &[u8]| Index::decode(bytes, &folder, SystemTime::now()).is_some();
        let bytes = std::fs::read(folder.join("index.scip")).unwrap();
        // One that is still being written. It can only end between two documents.
        let whole = (0..bytes.len()).filter(|end| decode(&bytes[..*end])).count();
        assert!(whole <= 3, "{whole}");
        // A length that is larger than the file, and a number that does not end
        assert!(!decode(&[1 << 3 | 2, 255, 255, 255, 255, 15]));
        assert!(!decode(&[255; 20]));
        assert!(!decode(b"SELECT * FROM wallets"));
        assert!(Index::read(&folder.join("src/lib.rs")).is_none());
        assert!(Index::read(&folder.join("missing.scip")).is_none());
        assert!(Index::read(&folder).is_none());
    }
}
