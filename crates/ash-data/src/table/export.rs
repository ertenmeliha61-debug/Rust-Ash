//! Records as a file.

use super::cell::Cell;
use super::{Format, timezone};
use ash::opts::StreamStrategy;
use ash::prelude::*;
use ash::resource::Field;
use jiff::tz::TimeZone;
use rust_xlsxwriter::{ExcelDateTime, Workbook, Worksheet, XlsxError};
use std::io::Write;

/// Without another limit. A file with more rows is hardly for people.
const ROWS: usize = 100_000;
/// What fits into a sheet of Excel, below the headers.
const ROWS_OF_EXCEL: usize = 1_048_575;
/// Excel only knows 15 digits of a number.
const DIGITS_OF_EXCEL: usize = 15;

/// Writes the records of a query as a file with their public fields, and returns how many there are.
///
/// Policies apply like in every other read: set the actor on the query with `for_read`, or use [`Export`], which has
/// more options.
pub fn export(query: impl Into<Query>, format: Format, writer: impl Write) -> Result<usize> {
    Export::new(query).write(format, writer)
}

/// Records as a file, with options.
///
/// ```
/// # use ash::prelude::*;
/// # resource! {
/// #     pub Product, domain: Shop, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
/// #     actions { defaults [:read] }
/// # }
/// # domain! { pub Shop; resources { resource Product } }
/// use ash_data::table::{Export, Format};
///
/// # fn main() -> ash::Result<()> {
/// let mut file = vec![];
/// Export::new(Query::new(Product).sort("name"))
///     .fields(["name"])
///     .language("ko")
///     .timezone("Asia/Seoul")
///     .limit(5_000)
///     .opts(opts! { actor: map! { id: 1 } })
///     .write(Format::Xlsx, &mut file)?;
/// # Ok(())
/// # }
/// ```
pub struct Export {
    query: Query,
    fields: Option<Vec<Atom>>,
    language: Option<String>,
    timezone: Option<String>,
    limit: usize,
    bom: bool,
    opts: Opts,
}
impl Export {
    pub fn new(query: impl Into<Query>) -> Self {
        Export {
            query: query.into(),
            fields: None,
            language: None,
            timezone: None,
            limit: ROWS,
            bom: true,
            opts: Opts::new(),
        }
    }
    /// The columns, in this order: public attributes, calculations and aggregates. By default, these are all public
    /// attributes that are not sensitive.
    pub fn fields<'a>(mut self, fields: impl IntoIterator<Item = &'a str>) -> Self {
        self.fields = Some(fields.into_iter().map(Atom::new).collect());
        self
    }
    /// Uses the `labels` in this language as headers, such as `ko` or `zh-TW`. By default, and where there is no label,
    /// they are the names of the fields.
    pub fn language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }
    /// The timezone of times, such as `Asia/Seoul`. UTC by default.
    pub fn timezone(mut self, name: impl Into<String>) -> Self {
        self.timezone = Some(name.into());
        self
    }
    /// The most rows. More records are an error. 100 000 by default.
    pub fn limit(mut self, rows: usize) -> Self {
        self.limit = rows;
        self
    }
    /// Leaves out the mark at the beginning of a CSV file by which Excel knows that it is UTF-8.
    pub fn without_bom(mut self) -> Self {
        self.bom = false;
        self
    }
    /// The actor, the tenant and so on.
    pub fn opts(mut self, opts: impl Into<Opts>) -> Self {
        self.opts = opts.into();
        self
    }

    /// Writes the file. When this fails, the writer can have a part of a CSV file already.
    pub fn write(self, format: Format, writer: impl Write) -> Result<usize> {
        let timezone = timezone(self.timezone.as_deref().unwrap_or("UTC"))?;
        let columns = self.columns()?;
        let limit = match format {
            Format::Csv => self.limit,
            Format::Xlsx => self.limit.min(ROWS_OF_EXCEL),
        };
        let headers: Vec<String> = columns.iter().map(|field| self.header(field)).collect();
        let (bom, records) = (self.bom, self.records(&columns, limit)?);
        let names: Vec<Atom> = columns.iter().map(Field::name).collect();
        let rows = records.enumerate().map(|(index, record)| {
            if index >= limit {
                let message = format!(
                    "there are more than {limit} records. Filter them, or raise the `limit`"
                );
                return Err(AshError::unknown(message));
            }
            let record = record?;
            Ok(names.iter().map(|name| cell(&record, *name, &timezone)).collect())
        });
        match format {
            Format::Csv => write_csv(writer, bom, &headers, rows),
            Format::Xlsx => write_xlsx(writer, &headers, rows),
        }
    }
    fn columns(&self) -> Result<Vec<Field>> {
        let resource = self.query.resource;
        let columns = match &self.fields {
            None => resource
                .public_attributes()
                .filter(|attribute| !attribute.sensitive)
                .filter_map(|attribute| resource.public_field(attribute.name))
                .collect(),
            Some(names) => {
                let field = |name: &Atom| match resource.public_field(*name) {
                    None | Some(Field::Relationship(_)) => {
                        let message = format!("`{name}` is no public field with a value");
                        Err(AshError::framework(message).resource(resource))
                    }
                    Some(field) => Ok(field),
                };
                names.iter().map(field).collect::<Result<Vec<Field>>>()?
            }
        };
        // A column that the actor never sees does not have to be there.
        let names: Vec<Atom> = columns.iter().map(Field::name).collect();
        let names: Vec<&str> = names.iter().map(Atom::as_str).collect();
        let actor = self.opts.actor.clone().or_else(|| self.query.private.actor.clone());
        let is_system = self.opts.authorize == Some(false);
        if is_system || resource.authorizers().is_empty() {
            return Ok(columns);
        }
        let visible = ash::visible_fields(resource, actor.unwrap_or_default(), &names, ())?;
        let is_visible =
            |field: &Field| visible.iter().any(|(name, can)| *can && *name == field.name());
        Ok(columns.into_iter().filter(is_visible).collect())
    }
    fn header(&self, field: &Field) -> String {
        let (name, labels) = match field {
            Field::Attribute(field) => (field.name, &field.labels),
            Field::Relationship(field) => (field.name, &field.labels),
            Field::Calculation(field) => (field.name, &field.labels),
            Field::Aggregate(field) => (field.name, &field.labels),
        };
        let labels = labels.or_usual(name.as_str());
        let label = self.language.as_deref().and_then(|language| labels.get(language));
        label.unwrap_or(name.as_str()).to_owned()
    }
    fn records(
        self,
        columns: &[Field],
        limit: usize,
    ) -> Result<Box<dyn Iterator<Item = Result<Record>> + Send>> {
        let (mut attributes, mut others) = (vec![], vec![]);
        for column in columns {
            let list =
                if matches!(column, Field::Attribute(_)) { &mut attributes } else { &mut others };
            list.push(column.name());
        }
        let names: Vec<&str> = attributes.iter().map(Atom::as_str).collect();
        let most = self.query.limit.unwrap_or(usize::MAX).min(limit.saturating_add(1));
        let query = self.query.select(&names).load(others).limit(most);
        let mut opts = self.opts;
        opts.allow_stream_with.get_or_insert(StreamStrategy::FullRead);
        ash::stream(query, opts)
    }
}
fn cell(record: &Record, name: Atom, timezone: &TimeZone) -> Cell {
    Cell::of(&record.value(name), timezone)
}

fn write_csv(
    mut writer: impl Write,
    bom: bool,
    headers: &[String],
    rows: impl Iterator<Item = Result<Vec<Cell>>>,
) -> Result<usize> {
    if bom {
        writer.write_all("\u{feff}".as_bytes()).map_err(AshError::from_std)?;
    }
    let mut writer = csv::Writer::from_writer(writer);
    let headers = headers.iter().map(|header| Cell::Text(header.clone()).to_csv());
    writer.write_record(headers).map_err(AshError::from_std)?;
    let mut count = 0;
    for row in rows {
        writer.write_record(row?.iter().map(Cell::to_csv)).map_err(AshError::from_std)?;
        count += 1;
    }
    writer.flush().map_err(AshError::from_std)?;
    Ok(count)
}

fn write_xlsx(
    mut writer: impl Write,
    headers: &[String],
    rows: impl Iterator<Item = Result<Vec<Cell>>>,
) -> Result<usize> {
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    let formats = Formats::new();
    let headers: Vec<Cell> = headers.iter().map(|header| Cell::Text(header.clone())).collect();
    write_row(sheet, 0, &headers, &formats)?;
    let mut count = 0;
    for row in rows {
        count += 1;
        write_row(sheet, count as u32, &row?, &formats)?;
    }
    sheet.set_freeze_panes(1, 0).map_err(AshError::from_std)?;
    let file = book.save_to_buffer().map_err(AshError::from_std)?;
    writer.write_all(&file).map_err(AshError::from_std)?;
    Ok(count)
}
struct Formats {
    header: rust_xlsxwriter::Format,
    date: rust_xlsxwriter::Format,
    time: rust_xlsxwriter::Format,
}
impl Formats {
    fn new() -> Self {
        let format = rust_xlsxwriter::Format::new;
        Formats {
            header: format().set_bold(),
            date: format().set_num_format("yyyy-mm-dd"),
            time: format().set_num_format("yyyy-mm-dd hh:mm:ss"),
        }
    }
}
fn write_row(sheet: &mut Worksheet, row: u32, cells: &[Cell], formats: &Formats) -> Result<()> {
    for (index, cell) in cells.iter().enumerate() {
        let column = u16::try_from(index)
            .map_err(|_| AshError::framework("Excel has at most 16384 columns"))?;
        write_cell(sheet, row, column, cell, formats).map_err(|error| {
            let place = format!("row {}, column {}", u64::from(row) + 1, index + 1);
            AshError::unknown(format!("{place}: {error}. CSV has no such limits"))
        })?;
    }
    Ok(())
}
fn write_cell(
    sheet: &mut Worksheet,
    row: u32,
    column: u16,
    cell: &Cell,
    formats: &Formats,
) -> std::result::Result<(), XlsxError> {
    match cell {
        Cell::Empty => return Ok(()),
        // `write_string` never makes a formula.
        Cell::Text(text) if row == 0 => {
            sheet.write_string_with_format(row, column, text, &formats.header)?
        }
        Cell::Text(text) => sheet.write_string(row, column, text)?,
        Cell::Number(number) => match (digits(number) <= DIGITS_OF_EXCEL, number.parse::<f64>()) {
            (true, Ok(number)) => sheet.write_number(row, column, number)?,
            _ => sheet.write_string(row, column, number)?,
        },
        Cell::Bool(value) => sheet.write_boolean(row, column, *value)?,
        Cell::Date(date) => match excel_date(*date) {
            Some(date) => sheet.write_datetime_with_format(row, column, date, &formats.date)?,
            None => sheet.write_string(row, column, cell.to_csv())?,
        },
        Cell::DateTime(time, _) => {
            let clock = time.time();
            let excel = excel_date(time.date()).and_then(|date| {
                let part = |part: i8| u8::try_from(part).ok();
                let milli = u16::try_from(clock.millisecond()).ok()?;
                let (hour, minute) = (clock.hour() as u16, part(clock.minute())?);
                date.and_hms_milli(hour, minute, part(clock.second())?, milli).ok()
            });
            match excel {
                Some(time) => sheet.write_datetime_with_format(row, column, time, &formats.time)?,
                None => sheet.write_string(row, column, cell.to_csv())?,
            }
        }
    };
    Ok(())
}
/// Excel begins in 1900.
fn excel_date(date: jiff::civil::Date) -> Option<ExcelDateTime> {
    let part = |part: i8| u8::try_from(part).ok();
    let year = u16::try_from(date.year()).ok().filter(|year| *year >= 1900)?;
    ExcelDateTime::from_ymd(year, part(date.month())?, part(date.day())?).ok()
}
fn digits(number: &str) -> usize {
    let digits = number.trim_start_matches(['-', '0', '.']);
    digits.chars().filter(char::is_ascii_digit).count()
}
