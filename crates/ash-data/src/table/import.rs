//! Rows of a file as records.

use super::cell::Cell;
use super::{Format, timezone};
use ash::prelude::*;
use ash::resource::ActionType;
use ash::types::{StorageType, storage_type};
use ash::{Labels, data_layer};
use calamine::{Reader, Xlsx};
use jiff::tz::TimeZone;
use std::io::{Cursor, Read};

const ROWS: usize = 10_000;
/// 20 MB
const BYTES: u64 = 20 * 1024 * 1024;
/// A single cell far to the right would need room for all in between.
const COLUMNS: usize = 500;

/// What an import has done.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The rows of the file, without the headers and empty rows.
    pub rows: usize,
    /// How many records were created.
    pub created: usize,
    /// What is wrong, from top to bottom.
    pub problems: Vec<Problem>,
}
/// Something that is wrong with a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// As a spreadsheet counts them: the headers are in row 1.
    pub row: usize,
    /// The header of the column, if it is about one.
    pub column: Option<String>,
    /// The attribute or argument, if it is about one.
    pub field: Option<Atom>,
    pub message: String,
}

/// Reads a file, and calls a create action for each of its rows. Either all rows are created, or none.
///
/// The headers are names of attributes and arguments that the action accepts, or their labels in any language. `opts` has
/// the actor, the tenant and so on. [`Import`] has more options.
pub fn import(
    resource: impl Into<Resource>,
    action: impl Into<Atom>,
    reader: impl Read,
    format: Format,
    opts: impl Into<Opts>,
) -> Result<Report> {
    Import::new(resource, action).opts(opts).read(format, reader)
}

/// The rows of a file as records, with options.
///
/// ```
/// # use ash::prelude::*;
/// # resource! {
/// #     pub Product, domain: Shop, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
/// #     actions { defaults [:read, create: :*] }
/// # }
/// # domain! { pub Shop; resources { resource Product } }
/// use ash_data::table::{Format, Import};
///
/// # fn main() -> ash::Result<()> {
/// let file = "Name\nTea\n";
/// let report = Import::new(Product, "create")
///     .timezone("Asia/Seoul")
///     .limit(500)
///     .dry_run()
///     .read(Format::Csv, file.as_bytes())?;
/// assert_eq!((report.rows, report.created), (1, 0));
/// # Ok(())
/// # }
/// ```
pub struct Import {
    resource: Resource,
    action: Atom,
    timezone: Option<String>,
    limit: usize,
    max_bytes: u64,
    dry_run: bool,
    keep_valid: bool,
    ignore_unknown: bool,
    opts: Opts,
}
impl Import {
    pub fn new(resource: impl Into<Resource>, action: impl Into<Atom>) -> Self {
        Import {
            resource: resource.into(),
            action: action.into(),
            timezone: None,
            limit: ROWS,
            max_bytes: BYTES,
            dry_run: false,
            keep_valid: false,
            ignore_unknown: false,
            opts: Opts::new(),
        }
    }
    /// The timezone of times without one, such as `Asia/Seoul`. UTC by default.
    pub fn timezone(mut self, name: impl Into<String>) -> Self {
        self.timezone = Some(name.into());
        self
    }
    /// The most rows. A file with more is refused. 10 000 by default.
    pub fn limit(mut self, rows: usize) -> Self {
        self.limit = rows;
        self
    }
    /// The size of the largest file. 20 MB by default.
    pub fn max_bytes(mut self, bytes: u64) -> Self {
        self.max_bytes = bytes;
        self
    }
    /// Only checks the rows, and creates nothing.
    pub fn dry_run(mut self) -> Self {
        self.dry_run = true;
        self
    }
    /// Creates the rows that are right, also when others are not. Each has a transaction of its own then.
    pub fn keep_valid(mut self) -> Self {
        self.keep_valid = true;
        self
    }
    /// Skips columns that the action does not know. They are a problem otherwise, since a wrong header would lose data.
    pub fn ignore_unknown(mut self) -> Self {
        self.ignore_unknown = true;
        self
    }
    /// The actor, the tenant and so on.
    pub fn opts(mut self, opts: impl Into<Opts>) -> Self {
        self.opts = opts.into();
        self
    }

    /// Reads the file. An error is about the whole file, or about what the actor may do. What is wrong with single rows is
    /// in the report.
    pub fn read(self, format: Format, reader: impl Read) -> Result<Report> {
        let timezone = timezone(self.timezone.as_deref().unwrap_or("UTC"))?;
        let mut bytes = vec![];
        let mut reader = reader.take(self.max_bytes.saturating_add(1));
        reader.read_to_end(&mut bytes).map_err(AshError::from_std)?;
        if bytes.len() as u64 > self.max_bytes {
            return Err(wrong_file(format!("it is larger than {} bytes", self.max_bytes)));
        }
        let rows = match format {
            Format::Csv => csv_rows(&bytes, self.limit)?,
            Format::Xlsx => xlsx_rows(bytes, self.limit)?,
        };
        self.create(rows, &timezone)
    }

    fn create(self, rows: Vec<Row>, timezone: &TimeZone) -> Result<Report> {
        let mut rows = rows.into_iter();
        let Some(headers) = rows.next() else {
            return Err(wrong_file(
                "it is empty. The first row has the names of the columns".into(),
            ));
        };
        let mut report = Report::default();
        let columns = self.columns(headers, &mut report.problems)?;
        if !report.problems.is_empty() {
            report.rows = rows.len();
            return Ok(report);
        }

        let mut inputs = vec![];
        for row in rows {
            report.rows += 1;
            let (input, problems) = row.input(&columns, timezone);
            let problems = match problems.is_empty() {
                true => self.check(&input, row.number, &columns)?,
                false => problems,
            };
            if problems.is_empty() {
                inputs.push((row.number, input));
            }
            report.problems.extend(problems);
        }
        if self.dry_run || (!report.problems.is_empty() && !self.keep_valid) {
            return Ok(report);
        }
        match self.keep_valid {
            true => self.create_each(inputs, &columns, &mut report)?,
            false => self.create_all(inputs, &columns, &mut report)?,
        }
        report.problems.sort_by_key(|problem| problem.row);
        Ok(report)
    }
    fn options(&self) -> Opts {
        Opts { action: Some(self.action), ..self.opts.clone() }
    }
    /// Runs the changes and validations of the action, but not the action.
    fn check(&self, input: &Map, row: usize, columns: &[Column]) -> Result<Vec<Problem>> {
        let opts = self.opts.clone();
        let changeset = Changeset::for_create(self.resource, self.action, input.clone(), opts);
        match changeset.to_error() {
            Some(error) => problems(&error, row, columns),
            None => Ok(vec![]),
        }
    }
    fn create_each(
        &self,
        inputs: Vec<(usize, Map)>,
        columns: &[Column],
        report: &mut Report,
    ) -> Result<()> {
        for (row, input) in inputs {
            match ash::create_input(self.resource, input, self.options()) {
                Ok(_) => report.created += 1,
                Err(error) => report.problems.extend(problems(&error, row, columns)?),
            }
        }
        Ok(())
    }
    fn create_all(
        &self,
        inputs: Vec<(usize, Map)>,
        columns: &[Column],
        report: &mut Report,
    ) -> Result<()> {
        let mut last = 0;
        let created = ash::transact(&[self.resource], || {
            for (row, input) in &inputs {
                last = *row;
                ash::create_input(self.resource, input.clone(), self.options())?;
            }
            Ok(())
        });
        match created {
            Ok(()) => report.created = inputs.len(),
            Err(error) => {
                report.problems.extend(problems(&error, last, columns)?);
                if !data_layer::can(self.resource, data_layer::Feature::Transact) {
                    // Nothing can be taken back.
                    report.created = inputs.iter().filter(|(row, _)| *row < last).count();
                }
            }
        }
        Ok(())
    }

    /// Finds the input for each header.
    fn columns(&self, headers: Row, problems: &mut Vec<Problem>) -> Result<Vec<Column>> {
        let resource = self.resource;
        let action = resource.action_of_type(self.action, ActionType::Create).ok_or_else(|| {
            let message = format!("`{}` has no create action `{}`", resource.name(), self.action);
            AshError::framework(message)
        })?;
        let arguments =
            action.arguments.iter().filter(|argument| argument.public).map(|argument| {
                (
                    argument.name,
                    &argument.labels,
                    storage_type(&argument.type_, &argument.constraints),
                )
            });
        let attributes = action.accepted().iter().filter_map(|name| resource.attribute(*name));
        let attributes = attributes.map(|attribute| {
            let storage = storage_type(&attribute.type_, &attribute.constraints);
            (attribute.name, &attribute.labels, storage)
        });
        let known: Vec<(Atom, &Labels, StorageType)> = arguments.chain(attributes).collect();
        let mut columns: Vec<Column> = vec![];
        for (index, cell) in headers.cells.into_iter().enumerate() {
            let header = match cell {
                Ok(Cell::Text(header)) => header,
                Ok(Cell::Number(header)) => header,
                _ => continue,
            };
            let mut problem = |message: String| {
                let column = Some(header.clone());
                problems.push(Problem { row: headers.number, column, field: None, message });
            };
            let wanted = header.trim().to_lowercase();
            let by_name = known.iter().find(|(name, _, _)| name.as_str() == wanted);
            let mut by_label = known.iter().filter(|(name, labels, _)| {
                labels
                    .or_usual(name.as_str())
                    .iter()
                    .any(|(_, label)| label.to_lowercase() == wanted)
            });
            let found = match (by_name, by_label.next(), by_label.next()) {
                (Some(found), ..) | (None, Some(found), None) => found,
                (None, Some(_), Some(_)) => {
                    problem("several fields are called like this. Use the name of one".to_owned());
                    continue;
                }
                (None, None, _) if self.ignore_unknown => continue,
                (None, None, _) => {
                    let names: Vec<&str> = known.iter().map(|(name, _, _)| name.as_str()).collect();
                    problem(format!("there is no such column. There are {}", names.join(", ")));
                    continue;
                }
            };
            if columns.iter().any(|column| column.field == found.0) {
                problem("this column is there twice".to_owned());
                continue;
            }
            columns.push(Column { index, header, field: found.0, storage: found.2.clone() });
        }
        if columns.is_empty() && problems.is_empty() {
            return Err(wrong_file("its first row has no known column".to_owned()));
        }
        Ok(columns)
    }
}

struct Column {
    /// Its place in the file.
    index: usize,
    header: String,
    field: Atom,
    storage: StorageType,
}
struct Row {
    number: usize,
    cells: Vec<Result<Cell, String>>,
}
impl Row {
    fn is_empty(&self) -> bool {
        self.cells.iter().all(|cell| *cell == Ok(Cell::Empty))
    }
    fn input(&self, columns: &[Column], timezone: &TimeZone) -> (Map, Vec<Problem>) {
        let (mut input, mut problems) = (Map::new(), vec![]);
        for column in columns {
            match self.cells.get(column.index) {
                None => {}
                // An empty cell is not given, so that defaults apply.
                Some(Ok(cell)) => {
                    if let Some(value) = cell.clone().into_value(&column.storage, timezone) {
                        input.put(column.field, value);
                    }
                }
                Some(Err(message)) => problems.push(Problem {
                    row: self.number,
                    column: Some(column.header.clone()),
                    field: Some(column.field),
                    message: message.clone(),
                }),
            }
        }
        (input, problems)
    }
}

/// What is wrong with the input. Anything else, such as a policy, is an error of the whole import.
fn problems(error: &AshError, row: usize, columns: &[Column]) -> Result<Vec<Problem>> {
    if error.class() != ErrorClass::Invalid {
        return Err(error.clone());
    }
    let problem = |error: &AshError| {
        let field = error.get_field().or_else(|| {
            let fields = error.get("fields").and_then(Value::as_list)?;
            fields.first().and_then(Value::as_atom)
        });
        let column = columns.iter().find(|column| Some(column.field) == field);
        let column = column.map(|column| column.header.clone());
        Problem { row, column, field, message: message_of(error) }
    };
    Ok(error.leaves().into_iter().map(problem).collect())
}
fn message_of(error: &AshError) -> String {
    let Some(message) = error.get_message() else { return error.message_text() };
    let fill = |message: String, (name, value): (&Atom, &Value)| {
        message.replace(&format!("%{{{name}}}"), &value.to_string())
    };
    error.data().vars.iter().map(|(name, value)| (name, value)).fold(message.to_owned(), fill)
}

fn wrong_file(problem: String) -> AshError {
    AshError::invalid_argument("file", problem)
}
fn too_many(limit: usize) -> AshError {
    wrong_file(format!("it has more than {limit} rows"))
}
fn csv_rows(bytes: &[u8], limit: usize) -> Result<Vec<Row>> {
    let text = std::str::from_utf8(bytes).map_err(|_| {
        wrong_file("it is not UTF-8. Save it as \"CSV UTF-8\", or as an Excel file".to_owned())
    })?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader =
        csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(text.as_bytes());
    let mut rows = vec![];
    for (index, record) in reader.records().enumerate() {
        let record = record.map_err(|error| wrong_file(error.to_string()))?;
        let cells = record.iter().map(|text| Ok(Cell::from_csv(text))).collect();
        // The reader skips empty lines, and the text of a cell can have several.
        push(&mut rows, Row { number: index + 1, cells }, limit)?;
    }
    Ok(rows)
}
/// The first sheet of a file.
fn xlsx_rows(bytes: Vec<u8>, limit: usize) -> Result<Vec<Row>> {
    let wrong = |error: calamine::XlsxError| wrong_file(format!("it is no Excel file: {error}"));
    let mut book: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(wrong)?;
    let Some(sheet) = book.sheet_names().into_iter().next() else { return Ok(vec![]) };
    let mut reader = book.worksheet_cells_reader(&sheet).map_err(wrong)?;
    let mut rows = vec![];
    let mut row = Row { number: 1, cells: vec![] };
    while let Some(cell) = reader.next_cell().map_err(wrong)? {
        let (number, column) = cell.get_position();
        let (number, column) = (number as usize + 1, column as usize);
        if column >= COLUMNS {
            return Err(wrong_file(format!("it has more than {COLUMNS} columns")));
        }
        if number != row.number {
            let done = std::mem::replace(&mut row, Row { number, cells: vec![] });
            push(&mut rows, done, limit)?;
        }
        if row.cells.len() <= column {
            row.cells.resize(column + 1, Ok(Cell::Empty));
        }
        row.cells[column] = Cell::from_xlsx(cell.get_value());
    }
    push(&mut rows, row, limit)?;
    Ok(rows)
}
fn push(rows: &mut Vec<Row>, row: Row, limit: usize) -> Result<()> {
    if row.is_empty() {
        return Ok(());
    }
    // The first one has the headers.
    if rows.len() > limit {
        return Err(too_many(limit));
    }
    rows.push(row);
    Ok(())
}
