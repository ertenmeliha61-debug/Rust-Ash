//! Finds out where the parts of `resource! { .. }` and similar macros are in a source file, and
//! changes them without touching anything else.

use crate::name::Name;
use crate::text::{Edit, apply, indentation, indented, line_start, rest_of_line};
use proc_macro2::{Delimiter, Group, Spacing, TokenStream, TokenTree};
use std::ops::Range;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Resource,
    ResourceFragment,
    Domain,
    DomainFragment,
    /// `enum_type!`, `new_type!` and other macros that define a type.
    Type,
    Signals,
}
impl Kind {
    /// The kind of definition that a macro makes.
    pub fn of_macro(name: &str) -> Option<Kind> {
        Some(match name {
            "resource" => Kind::Resource,
            "resource_fragment" => Kind::ResourceFragment,
            "domain" => Kind::Domain,
            "domain_fragment" => Kind::DomainFragment,
            "enum_type" | "new_type" | "typed_struct" => Kind::Type,
            "signals" => Kind::Signals,
            _ => return None,
        })
    }
}

/// `pub Ticket, domain: Support; attributes { .. }`. All positions are bytes in the file.
#[derive(Clone, Debug)]
pub struct Definition {
    pub kind: Kind,
    pub name: String,
    /// The module that contains the definition.
    pub module: Vec<String>,
    pub file: PathBuf,
    pub options: Vec<HeaderOption>,
    pub sections: Vec<Section>,
    /// Where the header ends, without the `;`.
    header_end: usize,
    has_semicolon: bool,
    /// What is inside of the braces.
    body: Range<usize>,
}
/// `domain: Support` in the header.
#[derive(Clone, Debug)]
pub struct HeaderOption {
    pub name: String,
    /// The comma in front of it.
    start: usize,
    pub value: Range<usize>,
    tokens: Vec<TokenTree>,
}
/// `attributes { .. }`
#[derive(Clone, Debug)]
pub struct Section {
    pub name: String,
    /// What is inside of the braces.
    body: Range<usize>,
    tokens: Vec<TokenTree>,
}
/// Something in a section: `attribute :title, :string { .. }`
#[derive(Clone, Debug)]
pub struct Entry {
    pub keyword: String,
    pub range: Range<usize>,
    /// The tokens after the keyword.
    pub tokens: Vec<TokenTree>,
}

pub(crate) fn range(tokens: &[TokenTree]) -> Option<Range<usize>> {
    Some(tokens.first()?.span().byte_range().start..tokens.last()?.span().byte_range().end)
}
fn is_punct(token: Option<&TokenTree>, c: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == c)
}
fn inside(group: &Group) -> Range<usize> {
    group.span_open().byte_range().end..group.span_close().byte_range().start
}
/// The text of tokens without whitespace, to compare them.
pub(crate) fn compact(tokens: impl IntoIterator<Item = TokenTree>) -> String {
    tokens.into_iter().collect::<TokenStream>().to_string().split_whitespace().collect()
}
/// `name:` or `name?:`, but not `name::`. Returns the name and the number of tokens.
fn key(tokens: &[TokenTree]) -> Option<(String, usize)> {
    let TokenTree::Ident(ident) = tokens.first()? else { return None };
    let mut name = ident.to_string();
    let mut length = 1;
    if is_punct(tokens.get(length), '?') {
        name.push('?');
        length += 1;
    }
    let is_colon = match tokens.get(length)? {
        TokenTree::Punct(colon) if colon.as_char() == ':' => {
            colon.spacing() == Spacing::Alone || !is_punct(tokens.get(length + 1), ':')
        }
        _ => false,
    };
    is_colon.then_some((name, length + 1))
}

impl Definition {
    /// Parses what is inside of a macro call. `None` when it has no name.
    pub(crate) fn parse(
        kind: Kind,
        stream: TokenStream,
        body: Range<usize>,
        module: &[String],
        file: PathBuf,
    ) -> Option<Definition> {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        let mut at = 0;
        // Doc comments and other attributes, and the visibility
        while is_punct(tokens.get(at), '#') {
            at += 2;
        }
        if matches!(tokens.get(at), Some(TokenTree::Ident(ident)) if ident == "pub") {
            at += 1;
            at += usize::from(matches!(tokens.get(at), Some(TokenTree::Group(_))));
        }
        let TokenTree::Ident(name) = tokens.get(at)? else { return None };
        let mut definition = Definition {
            kind,
            name: name.to_string(),
            module: module.to_vec(),
            file,
            options: vec![],
            sections: vec![],
            header_end: name.span().byte_range().end,
            has_semicolon: false,
            body,
        };
        at = definition.parse_header(&tokens, at + 1);
        definition.parse_sections(&tokens[at..]);
        Some(definition)
    }
    /// Parses the options, and returns the position after the `;`.
    fn parse_header(&mut self, tokens: &[TokenTree], mut at: usize) -> usize {
        while is_punct(tokens.get(at), ',') {
            let start = tokens[at].span().byte_range().start;
            let Some((name, length)) = key(&tokens[at + 1..]) else {
                // A trailing comma
                at += 1;
                break;
            };
            let first = at + 1 + length;
            at = first;
            while at < tokens.len()
                && !is_punct(tokens.get(at), ';')
                && !(is_punct(tokens.get(at), ',')
                    && (key(&tokens[at + 1..]).is_some() || is_punct(tokens.get(at + 1), ';')))
            {
                at += 1;
            }
            let value = &tokens[first..at];
            let Some(range) = range(value) else { break };
            self.header_end = range.end;
            self.options.push(HeaderOption { name, start, value: range, tokens: value.to_vec() });
        }
        if is_punct(tokens.get(at), ';') {
            self.has_semicolon = true;
            at += 1;
        }
        at
    }
    fn parse_sections(&mut self, tokens: &[TokenTree]) {
        for pair in tokens.windows(2) {
            if let [TokenTree::Ident(name), TokenTree::Group(group)] = pair
                && group.delimiter() == Delimiter::Brace
            {
                self.sections.push(Section {
                    name: name.to_string(),
                    body: inside(group),
                    tokens: group.stream().into_iter().collect(),
                });
            }
        }
    }

    /// The name in the crate.
    pub fn full_name(&self) -> Name {
        Name::defined_in(&self.module, &self.name)
    }
    pub fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|section| section.name == name)
    }
    pub fn option(&self, name: &str) -> Option<&HeaderOption> {
        self.options.iter().find(|option| option.name == name)
    }
    /// The entries of a section that start with one of the keywords.
    pub fn entries(&self, section: &str, keywords: &[&str]) -> Vec<Entry> {
        let sections = self.sections.iter().filter(|found| found.name == section);
        let all = sections.flat_map(|found| entries(&found.tokens, keywords_of(section)));
        all.filter(|entry| keywords.contains(&entry.keyword.as_str())).collect()
    }

    /// The entries of a section with any of its keywords.
    pub fn all_entries(&self, section: &str) -> Vec<Entry> {
        self.entries(section, keywords_of(section))
    }

    /// Adds code to the end of a section, which is created when it is missing.
    pub fn add_to_section(&self, text: &str, section: &str, code: &str) -> String {
        if let Some(section) = self.section(section) {
            return apply(text, add_to_block(text, &section.body, code, false));
        }
        let block = format!("{section} {{\n{}\n}}", indented(code, "    "));
        let mut edits = add_to_block(text, &self.body, &block, true);
        if !self.has_semicolon {
            edits.push(Edit::insert(self.header_end, ";"));
        }
        apply(text, edits)
    }
    /// Adds an option to the header, or changes its value.
    pub fn set_option(&self, text: &str, name: &str, value: &str) -> String {
        let edit = match self.option(name) {
            Some(option) => Edit { range: option.value.clone(), text: value.into() },
            None => {
                let start = line_start(text, self.header_end);
                let length = text[start..self.header_end].chars().count();
                let option = format!("{name}: {value}");
                let fits = length + option.len() + 3 <= 100;
                let indent = indentation(text, self.header_end);
                let has_own_line = self.options.first().is_some_and(|option| option.start < start);
                let separator = match (fits, has_own_line) {
                    (true, _) => ", ".into(),
                    (false, true) => format!(",\n{indent}"),
                    (false, false) => format!(",\n{indent}    "),
                };
                Edit::insert(self.header_end, &format!("{separator}{option}"))
            }
        };
        apply(text, vec![edit])
    }
    pub fn remove_option(&self, text: &str, name: &str) -> String {
        let edits = self
            .option(name)
            .map(|option| Edit { range: option.start..option.value.end, text: String::new() });
        apply(text, edits.into_iter().collect())
    }
    /// Adds an item to an option with a list, unless something with the same name is in it.
    pub fn add_to_option(&self, text: &str, name: &str, item: &str) -> String {
        let Some(option) = self.option(name) else {
            return self.set_option(text, name, &format!("[{item}]"));
        };
        if option.contains(item) {
            return text.to_owned();
        }
        let edit = match option.list() {
            Some(list) => add_to_list(text, &inside(list), item),
            None => Edit {
                range: option.value.clone(),
                text: format!("[{}, {item}]", &text[option.value.clone()]),
            },
        };
        apply(text, vec![edit])
    }
}
impl HeaderOption {
    fn list(&self) -> Option<&Group> {
        match &self.tokens[..] {
            [TokenTree::Group(group)] if group.delimiter() == Delimiter::Bracket => Some(group),
            _ => None,
        }
    }
    /// The paths in the value, without whitespace.
    pub fn items(&self) -> Vec<String> {
        let tokens = match self.list() {
            Some(list) => list.stream().into_iter().collect(),
            None => self.tokens.clone(),
        };
        let items = tokens.split(|token| is_punct(Some(token), ','));
        items.map(|item| compact(item.to_vec())).filter(|item| !item.is_empty()).collect()
    }
    /// Whether an item has the same last segment.
    fn contains(&self, item: &str) -> bool {
        let last = |path: &str| path.rsplit("::").next().unwrap_or_default().trim().to_owned();
        self.items().iter().any(|existing| last(existing) == last(item))
    }
}

/// What the entries of a section can start with.
fn keywords_of(section: &str) -> &'static [&'static str] {
    match section {
        "attributes" => &[
            "attribute",
            "create_timestamp",
            "update_timestamp",
            "integer_primary_key",
            "uuid_primary_key",
            "uuid_v7_primary_key",
            "timestamps",
        ],
        "relationships" => &["has_one", "has_many", "belongs_to", "many_to_many"],
        "actions" => {
            &["defaults", "default_accept", "create", "read", "update", "destroy", "action"]
        }
        "calculations" => &["calculate"],
        "identities" => &["identity"],
        "policies" => &["policy", "bypass", "policy_group", "default_access_type"],
        "code_interface" => &["define", "define_calculation", "domain", "define?"],
        "resources" => &["resource", "allow", "allow_unregistered?"],
        "resource" => &[
            "description",
            "labels",
            "base_filter",
            "default_context",
            "trace_name",
            "short_name",
            "plural_name",
            "require_primary_key?",
        ],
        // Of the extensions that the generators know
        "jobs" => &["schedule", "trigger"],
        "cache" => &["action"],
        "limits" => &["limit", "lock"],
        "states" => &["field", "initial", "transition", "state"],
        _ => &[],
    }
}
/// Splits tokens at the keywords.
fn entries(tokens: &[TokenTree], keywords: &[&str]) -> Vec<Entry> {
    let starts: Vec<usize> = (0..tokens.len())
        .filter(|index| {
            let previous = index.checked_sub(1).and_then(|index| tokens.get(index));
            let continues = [':', '.', '&', '^', '|'].iter().any(|c| is_punct(previous, *c));
            let keyword = name_at(tokens, *index);
            !continues && keyword.is_some_and(|keyword| keywords.contains(&keyword.as_str()))
        })
        .collect();
    let ends = starts.iter().skip(1).copied().chain([tokens.len()]);
    starts.iter().zip(ends).filter_map(|(start, end)| entry(tokens, *start, end)).collect()
}
/// A name with its question mark.
fn name_at(tokens: &[TokenTree], index: usize) -> Option<String> {
    let TokenTree::Ident(ident) = &tokens[index] else { return None };
    let suffix = if is_punct(tokens.get(index + 1), '?') { "?" } else { "" };
    Some(format!("{ident}{suffix}"))
}
fn entry(tokens: &[TokenTree], start: usize, mut end: usize) -> Option<Entry> {
    // The doc comment belongs to it, the one of the next entry does not
    let mut first = start;
    while first >= 2 && is_punct(tokens.get(first - 2), '#') {
        first -= 2;
    }
    while end >= start + 2 && is_punct(tokens.get(end - 2), '#') {
        end -= 2;
    }
    while end > start + 1 && [',', ';'].iter().any(|c| is_punct(tokens.get(end - 1), *c)) {
        end -= 1;
    }
    Some(Entry {
        keyword: name_at(tokens, start)?,
        range: range(&tokens[first..end])?,
        tokens: tokens[start + 1..end].to_vec(),
    })
}
impl Entry {
    /// The first argument, if it is a name: `title` for `attribute :title, :string`.
    pub fn name(&self) -> Option<String> {
        if !is_punct(self.tokens.first(), ':') {
            return None;
        }
        match self.tokens.get(1)? {
            TokenTree::Ident(ident) => {
                let suffix = ['?', '!'].into_iter().find(|c| is_punct(self.tokens.get(2), *c));
                Some(ident.to_string() + &suffix.map(String::from).unwrap_or_default())
            }
            TokenTree::Literal(literal) => {
                syn::parse_str::<syn::LitStr>(&literal.to_string()).ok().map(|text| text.value())
            }
            _ => None,
        }
    }
    /// The first argument, if it is a path: `ticket::Ticket` for `resource ticket::Ticket { .. }`.
    pub fn path(&self) -> String {
        let path = self.tokens.iter().take_while(|token| match token {
            TokenTree::Ident(_) => true,
            TokenTree::Punct(punct) => punct.as_char() == ':',
            _ => false,
        });
        compact(path.cloned())
    }
    /// The names in a list, and the keys: `read` and `create` for `defaults [:read, create: :*]`.
    pub fn listed_names(&self) -> Vec<String> {
        let Some(TokenTree::Group(list)) = self.tokens.first() else { return vec![] };
        let tokens: Vec<TokenTree> = list.stream().into_iter().collect();
        let items = tokens.split(|token| is_punct(Some(token), ','));
        let name = |item: &[TokenTree]| match item {
            [TokenTree::Punct(colon), TokenTree::Ident(name), ..] if colon.as_char() == ':' => {
                Some(name.to_string())
            }
            [TokenTree::Ident(name), ..] => Some(name.to_string()),
            // `{:create, :*}`
            [TokenTree::Group(tuple), ..] => match &*tuple.stream().into_iter().collect::<Vec<_>>()
            {
                [TokenTree::Punct(_), TokenTree::Ident(name), ..] => Some(name.to_string()),
                _ => None,
            },
            _ => None,
        };
        items.filter_map(name).collect()
    }
    /// The braces with the options.
    fn block(&self) -> Option<&Group> {
        match self.tokens.last()? {
            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => Some(group),
            _ => None,
        }
    }
    /// Whether an option was given, inline or in braces: `primary? true`.
    pub fn has_option(&self, name: &str, value: &str) -> bool {
        let is_set = |tokens: &[TokenTree]| {
            let name = format!("{name}{value}");
            (0..tokens.len()).any(|index| {
                let text = compact(tokens[index..].iter().take(4).cloned()).replacen(':', "", 1);
                text.starts_with(&name)
            })
        };
        is_set(&self.tokens)
            || self.block().is_some_and(|b| is_set(&b.stream().into_iter().collect::<Vec<_>>()))
    }
    /// The functions of a code interface in the braces.
    pub fn interfaces(&self) -> Vec<Entry> {
        let tokens: Vec<TokenTree> =
            self.block().map(|block| block.stream().into_iter().collect()).unwrap_or_default();
        entries(&tokens, &["define", "define_calculation", "namespace"])
    }
    /// Adds code to the options in braces.
    pub fn add_to_block(&self, text: &str, code: &str) -> String {
        let edits = match self.block() {
            Some(block) => add_to_block(text, &inside(block), code, false),
            None => {
                let indent = indentation(text, self.range.start);
                let code = indented(code, &format!("{indent}    "));
                vec![Edit::insert(self.range.end, &format!(" {{\n{code}\n{indent}}}"))]
            }
        };
        apply(text, edits)
    }
    /// Adds an item to the list after the keyword: `defaults [:read]`.
    pub fn add_to_list(&self, text: &str, item: &str) -> String {
        let Some(TokenTree::Group(list)) = self.tokens.first() else { return text.to_owned() };
        apply(text, vec![add_to_list(text, &inside(list), item)])
    }
    pub fn insert_before(&self, text: &str, code: &str) -> String {
        let indent = indentation(text, self.range.start);
        let code = indented(code, &indent).trim_start().to_owned();
        apply(text, vec![Edit::insert(self.range.start, &format!("{code}\n{indent}"))])
    }
    pub fn replace(&self, text: &str, code: &str) -> String {
        let indent = indentation(text, self.range.start);
        let code = indented(code, &indent).trim_start().to_owned();
        apply(text, vec![Edit { range: self.range.clone(), text: code }])
    }
    /// Removes the entry, with its line when nothing else is on it.
    pub fn remove(&self, text: &str) -> String {
        let Range { mut start, mut end } = self.range.clone();
        let rest = rest_of_line(text, end);
        let separator = rest.find([',', ';']).filter(|at| rest[..*at].trim().is_empty());
        end += separator.map_or(0, |at| at + 1);
        let line = line_start(text, start);
        if text[line..start].trim().is_empty() && rest_of_line(text, end).trim().is_empty() {
            start = line;
            end = text[end..].find('\n').map_or(text.len(), |at| end + at + 1);
        } else {
            end += text[end..].len() - text[end..].trim_start_matches([' ', '\t']).len();
        }
        apply(text, vec![Edit { range: start..end, text: String::new() }])
    }
}

/// Adds an item to the end of a list. Lists with several lines get another one.
pub(crate) fn add_to_list(text: &str, body: &Range<usize>, item: &str) -> Edit {
    let items = text[body.clone()].trim_end();
    let end = body.start + items.len();
    if items.contains('\n') {
        let separator = if items.ends_with(',') { "" } else { "," };
        let indent = indentation(text, end);
        return Edit::insert(end, &format!("{separator}\n{indent}{item},"));
    }
    let separator = match items.trim_start() {
        "" => "",
        items if items.ends_with(',') => " ",
        _ => ", ",
    };
    Edit::insert(end, &format!("{separator}{item}"))
}
/// Adds code in front of the closing brace of a block, on lines of its own, and maybe after a blank
/// line.
fn add_to_block(text: &str, body: &Range<usize>, code: &str, after_blank_line: bool) -> Vec<Edit> {
    let inner = &text[body.clone()];
    // The line of the closing brace is indented like the one of the block, unless they share it
    let has_lines = inner.contains('\n');
    let outer = indentation(text, if has_lines { body.end } else { body.start });
    let blank_line = if after_blank_line && !inner.trim().is_empty() { "\n" } else { "" };
    let code = format!("{blank_line}{}\n", indented(code, &format!("{outer}    ")));
    let last_line = inner.rsplit('\n').next().unwrap_or_default();
    if has_lines && last_line.trim().is_empty() {
        return vec![Edit::insert(body.end - last_line.len(), &code)];
    }
    let content_end = body.start + inner.trim_end().len();
    let mut edits = vec![Edit { range: content_end..body.end, text: format!("\n{code}{outer}") }];
    if !has_lines && !inner.trim().is_empty() {
        // The content of `{ .. }` gets a line of its own, too
        let content_start = body.end - inner.trim_start().len();
        edits.push(Edit { range: body.start..content_start, text: format!("\n{outer}    ") });
    }
    edits
}
