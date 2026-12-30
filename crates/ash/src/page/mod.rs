//! Pagination.

pub(crate) mod binding;
mod codec;
pub mod keyset;

use crate::{Atom, Opts, Query, Record, Value};

/// The `page` option of reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageOpts {
    /// `page: false`: do not paginate.
    pub disabled: bool,
    /// The number of records of a page.
    pub limit: Option<usize>,
    /// How many records are skipped, for offset pagination.
    pub offset: Option<usize>,
    /// The keyset to start after.
    pub after: Option<String>,
    /// The keyset to end before.
    pub before: Option<String>,
    /// Whether to count all records.
    pub count: Option<bool>,
    /// An additional filter that does not affect the count.
    pub filter: Option<crate::Expr>,
}
impl PageOpts {
    pub fn new() -> Self {
        PageOpts::default()
    }
    /// Reads everything, from an action that would return a page otherwise.
    pub fn disabled() -> Self {
        PageOpts { disabled: true, ..Default::default() }
    }
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }
    pub fn offset(mut self, offset: usize) -> Self {
        self.offset = Some(offset);
        self
    }
    /// The page after a record, by its keyset. See [`Page::keyset_of`].
    pub fn after(mut self, keyset: impl Into<String>) -> Self {
        self.after = Some(keyset.into());
        self
    }
    /// The page before a record, by its keyset. See [`Page::keyset_of`].
    pub fn before(mut self, keyset: impl Into<String>) -> Self {
        self.before = Some(keyset.into());
        self
    }
    /// Also counts all records.
    pub fn count(mut self, count: bool) -> Self {
        self.count = Some(count);
        self
    }
    pub fn filter(mut self, filter: crate::Expr) -> Self {
        self.filter = Some(filter);
        self
    }
}
impl PageOpts {
    /// Whether the options are consistent (`Ash.Page.page_opts/1`): keysets and offsets can not be
    /// mixed, and a page has at least one record.
    pub fn validate(&self) -> Result<(), String> {
        if self.limit == Some(0) {
            return Err("invalid value for :limit option: expected positive integer, got: 0".into());
        }
        if self.offset.is_some() && (self.after.is_some() || self.before.is_some()) {
            return Err(
                "unknown options [:offset], valid options are: [:before, :after, :limit, :filter, \
                 :count]"
                    .into(),
            );
        }
        Ok(())
    }
    /// The options as a value: `false`, or `[limit: 10, after: ".."]`.
    pub fn to_value(&self) -> Value {
        if self.disabled {
            return Value::Bool(false);
        }
        let options = [
            ("limit", Value::from(self.limit)),
            ("offset", Value::from(self.offset)),
            ("after", Value::from(self.after.clone())),
            ("before", Value::from(self.before.clone())),
            ("count", Value::from(self.count)),
            ("filter", Value::from(self.filter.clone())),
        ];
        let given = options.into_iter().filter(|(_, value)| !value.is_nil());
        Value::keyword(given.map(|(name, value)| (Atom::new(name), value)).collect())
    }
    /// Reads options that consist of plain values, given as a keyword or a map.
    pub fn from_value(value: &Value) -> crate::Result<PageOpts> {
        let invalid =
            || crate::AshError::new(crate::ErrorKind::InvalidPage).with("page", value.clone());
        let options: Vec<(&str, &Value)> = match value {
            Value::Nil => return Ok(PageOpts::default()),
            Value::Bool(page) => return Ok(PageOpts::from(*page)),
            Value::Keyword(options) => {
                options.iter().map(|(name, value)| (name.as_str(), value)).collect()
            }
            Value::Map(options) => options
                .iter()
                .map(|(name, value)| Some((name.as_text()?, value)))
                .collect::<Option<_>>()
                .ok_or_else(invalid)?,
            _ => return Err(invalid()),
        };
        let mut page = PageOpts::default();
        for (name, option) in options {
            let count =
                || option.as_int().and_then(|n| usize::try_from(n).ok()).ok_or_else(invalid);
            let keyset = || option.as_str().map(str::to_owned).ok_or_else(invalid);
            match name {
                _ if option.is_nil() => {}
                "limit" => page.limit = Some(count()?),
                "offset" => page.offset = Some(count()?),
                "after" => page.after = Some(keyset()?),
                "before" => page.before = Some(keyset()?),
                "count" => page.count = Some(option.as_bool().ok_or_else(invalid)?),
                "filter" => page.filter = Some(crate::Expr::value(option.clone())),
                _ => return Err(invalid()),
            }
        }
        page.validate().map_err(|_| invalid())?;
        Ok(page)
    }
}
impl From<bool> for PageOpts {
    /// `false` turns pagination off.
    fn from(value: bool) -> Self {
        PageOpts { disabled: !value, ..Default::default() }
    }
}

/// How the position of a page is described.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageType {
    /// By the number of records before it.
    Offset,
    /// By the record before or after it, which stays correct when records are added.
    Keyset,
}

/// A page of records. Dereferences to the records. Get other pages with [`crate::page()`].
#[derive(Clone, Debug)]
pub struct Page {
    pub type_: PageType,
    pub results: Vec<Record>,
    pub limit: Option<usize>,
    /// The total number of records, when it was requested.
    pub count: Option<usize>,
    /// Whether there are more records.
    pub more: bool,
    /// Offset pages only.
    pub offset: usize,
    /// Keyset pages only.
    pub before: Option<String>,
    /// Keyset pages only.
    pub after: Option<String>,
    /// The query and options that produced the page.
    pub rerun: Option<Box<(Query, Opts)>>,
}
impl Page {
    /// A page of the results of offset pagination. `query` is the one that was asked for, with its
    /// page options.
    pub fn offset(
        results: Vec<Record>,
        count: Option<usize>,
        query: Query,
        more: bool,
        opts: Opts,
    ) -> Self {
        let page = query.page.clone().unwrap_or_default();
        Page {
            type_: PageType::Offset,
            results,
            limit: page.limit,
            count,
            more,
            offset: page.offset.unwrap_or(0),
            before: None,
            after: None,
            rerun: Some(Box::new((query, opts))),
        }
    }
    /// A page of the results of keyset pagination.
    pub fn keyset(
        results: Vec<Record>,
        count: Option<usize>,
        query: Query,
        more: bool,
        opts: Opts,
    ) -> Self {
        let page = query.page.clone().unwrap_or_default();
        Page {
            type_: PageType::Keyset,
            results,
            limit: page.limit,
            count,
            more,
            offset: 0,
            before: page.before,
            after: page.after,
            rerun: Some(Box::new((query, opts))),
        }
    }
    /// The keyset of a record on this page, or of any record that was read by an action that
    /// supports keyset pagination.
    pub fn keyset_of(record: &Record) -> Option<&str> {
        record.get_metadata("keyset").and_then(Value::as_str)
    }
}
impl std::ops::Deref for Page {
    type Target = [Record];
    fn deref(&self) -> &[Record] {
        &self.results
    }
}
/// Which page to get relative to another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageRequest {
    Next,
    Prev,
    First,
    Last,
    /// Runs the same page again.
    Current,
    /// Offset pages only, starting at 1.
    Number(usize),
}

/// The result of a read: records, or a page of them. Dereferences to the records.
#[derive(Clone, Debug)]
pub enum Results {
    List(Vec<Record>),
    Page(Box<Page>),
}
impl Results {
    /// The records, of the page or all of them.
    pub fn into_records(self) -> Vec<Record> {
        match self {
            Results::List(records) => records,
            Results::Page(page) => page.results,
        }
    }
    /// The page, when the action was paginated.
    pub fn page(&self) -> Option<&Page> {
        match self {
            Results::Page(page) => Some(page),
            _ => None,
        }
    }
    /// The page, when the action was paginated.
    pub fn into_page(self) -> Option<Page> {
        match self {
            Results::Page(page) => Some(*page),
            _ => None,
        }
    }
    /// Changes the records, keeping the page.
    pub fn map_records<E>(
        self,
        f: impl FnOnce(Vec<Record>) -> Result<Vec<Record>, E>,
    ) -> Result<Self, E> {
        Ok(match self {
            Results::List(records) => Results::List(f(records)?),
            Results::Page(mut page) => {
                page.results = f(std::mem::take(&mut page.results))?;
                Results::Page(page)
            }
        })
    }
}
impl std::ops::Deref for Results {
    type Target = [Record];
    fn deref(&self) -> &[Record] {
        match self {
            Results::List(records) => records,
            Results::Page(page) => &page.results,
        }
    }
}
impl IntoIterator for Results {
    type Item = Record;
    type IntoIter = std::vec::IntoIter<Record>;
    fn into_iter(self) -> Self::IntoIter {
        self.into_records().into_iter()
    }
}
impl<'a> IntoIterator for &'a Results {
    type Item = &'a Record;
    type IntoIter = std::slice::Iter<'a, Record>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl From<Vec<Record>> for Results {
    fn from(value: Vec<Record>) -> Self {
        Results::List(value)
    }
}
