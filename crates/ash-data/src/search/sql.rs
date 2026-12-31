//! The search of PostgreSQL.
//!
//! Its words are found with `tsvector`, which knows where one ends in most languages. In Korean, Japanese and Chinese it
//! does not, so there, the text is searched for the characters with `ILIKE`.

use super::{Found, Settings};
use ash::prelude::*;
use ash::sort::SortOrder;
use ash_postgres::Postgres;

pub(super) fn search(settings: &Settings, words: &[&str]) -> Found {
    // A word without letters is nothing to `tsvector`.
    let by_characters = settings.partial
        || words.iter().any(|word| {
            word.chars().any(has_no_spaces) || !word.chars().any(char::is_alphanumeric)
        });
    if by_characters { by_characters_of(settings, words) } else { by_words(settings, words) }
}
/// Whether a character is from a script that is written without spaces between words, or, as in Korean, with endings that
/// PostgreSQL does not know.
fn has_no_spaces(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF             // Thai, Lao
        | 0x1000..=0x109F           // Burmese
        | 0x1100..=0x11FF           // Hangul
        | 0x1780..=0x17FF           // Khmer
        | 0x3005..=0x3007 | 0x3040..=0x318F | 0x31A0..=0x31FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xA960..=0xA97F | 0xAC00..=0xD7FF
        | 0xF900..=0xFAFF | 0xFF66..=0xFFDC
        | 0x20000..=0x3FFFF)
}
fn fragment(sql: String, args: impl IntoIterator<Item = Expr>) -> Expr {
    Expr::call("fragment", std::iter::once(sql.into()).chain(args).collect())
}

/// The text of a field, with `?` or a column.
fn text_of(field: &str) -> String {
    format!("coalesce({field}::text, '')")
}
/// The words of all fields. Those of the first one count most.
fn vector<'a>(language: Atom, fields: impl Iterator<Item = &'a str>) -> String {
    let weighted = fields.zip(["A", "B", "C", "D"]).map(|(field, weight)| {
        format!("setweight(to_tsvector('{language}'::regconfig, {}), '{weight}')", text_of(field))
    });
    format!("({})", weighted.collect::<Vec<_>>().join(" || "))
}
/// The texts of all fields as one.
fn all_texts<'a>(fields: impl Iterator<Item = &'a str>) -> String {
    format!("({})", fields.map(text_of).collect::<Vec<_>>().join(" || ' ' || "))
}

fn by_words(settings: &Settings, words: &[&str]) -> Found {
    // In quotes, `or` and `-` have no meaning. A quote has none inside of a word.
    let quoted: Vec<String> =
        words.iter().map(|word| format!("\"{}\"", word.replace('"', " "))).collect();
    let text = quoted.join(" ");
    let marks = || settings.fields.iter().map(|_| "?");
    let args = || {
        settings.languages.iter().flat_map(|_| {
            settings.fields.iter().map(|field| Expr::field(*field)).chain([text.clone().into()])
        })
    };
    let each = |f: &dyn Fn(String, Atom) -> String, separator: &str| {
        let parts =
            settings.languages.iter().map(|language| f(vector(*language, marks()), *language));
        parts.collect::<Vec<_>>().join(separator)
    };
    let query = |language: Atom| format!("websearch_to_tsquery('{language}'::regconfig, ?)");
    let filter = each(&|vector, language| format!("{vector} @@ {}", query(language)), " OR ");
    let rank = each(&|vector, language| format!("ts_rank({vector}, {})", query(language)), ", ");
    let rank = fragment(format!("greatest({rank})"), args());
    Found {
        filter: fragment(format!("({filter})"), args()),
        ranks: vec![(rank, "float", SortOrder::Desc)],
    }
}

fn by_characters_of(settings: &Settings, words: &[&str]) -> Found {
    let marks = || settings.fields.iter().map(|_| "?");
    let fields = || settings.fields.iter().map(|field| Expr::field(*field));
    let conditions = words.iter().map(|_| format!("{} ILIKE ?", all_texts(marks())));
    let conditions = conditions.collect::<Vec<_>>().join(" AND ");
    let args = words.iter().flat_map(|word| fields().chain([pattern(word).into()]));
    let filter = fragment(format!("({conditions})"), args);

    let whole = pattern(&words.join(" "));
    let count = settings.fields.len();
    let cases =
        (0..count).map(|index| format!("WHEN {} ILIKE ? THEN {}", text_of("?"), count - index));
    let cases = cases.collect::<Vec<_>>().join(" ");
    let args = fields().flat_map(|field| [field, whole.clone().into()]);
    let rank = fragment(format!("(CASE {cases} ELSE 0 END)"), args);
    // Of two names with the same word, the shorter one is closer to it.
    let length = fragment(format!("length({})", text_of("?")), fields().take(1));
    Found {
        filter,
        ranks: vec![(rank, "integer", SortOrder::Desc), (length, "integer", SortOrder::Asc)],
    }
}
/// A pattern for `ILIKE`, in which the characters of the text only stand for themselves.
fn pattern(text: &str) -> String {
    let mut pattern = String::from("%");
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    pattern + "%"
}

/// The SQL for the indexes of a search, for a migration of your own.
///
/// The one for each language is for words. The last one is for Korean, Japanese and Chinese, and for `partial?`. It needs the
/// extension `pg_trgm`, which comes with PostgreSQL, and helps for words of at least three characters.
///
/// ```no_run
/// # fn example(dish: ash::Resource) -> ash::Result<()> {
/// println!("{}", ash_data::search::index_sql(dish)?);
/// # Ok(())
/// # }
/// ```
pub fn index_sql(resource: impl Into<Resource>) -> Result<String> {
    let resource = resource.into();
    let Some(settings) = Settings::of(resource) else {
        let message = format!("`{}` has no section `search`", resource.name());
        return Err(AshError::framework(message));
    };
    let quote = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
    let table = Postgres::table(resource)?;
    let qualified = match Postgres::schema(resource) {
        Some(schema) => format!("{}.{}", quote(&schema), quote(&table)),
        None => quote(&table),
    };
    let column = |field: &Atom| {
        let source = resource.attribute(*field).map_or(*field, |attribute| attribute.source);
        quote(source.as_str())
    };
    let columns: Vec<String> = settings.fields.iter().map(column).collect();
    let columns = || columns.iter().map(String::as_str);
    let mut sql = String::new();
    for language in &settings.languages {
        let name = quote(&format!("{table}_search_{language}_index"));
        let vector = vector(*language, columns());
        sql += &format!("CREATE INDEX {name} ON {qualified} USING gin ({vector});\n");
    }
    let name = quote(&format!("{table}_search_text_index"));
    let texts = all_texts(columns());
    sql += "CREATE EXTENSION IF NOT EXISTS pg_trgm;\n";
    sql += &format!("CREATE INDEX {name} ON {qualified} USING gin ({texts} gin_trgm_ops);\n");
    Ok(sql)
}
