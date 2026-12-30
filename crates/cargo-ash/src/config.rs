//! Changes of the settings: the lists that are assigned to fields of `ash::config::Config`.

use crate::definition::{add_to_list, compact};
use crate::text::{Edit, apply, indentation};
use crate::{Name, Project, Result, domain};
use proc_macro2::{TokenStream, TokenTree};
use std::ops::Range;
use std::path::PathBuf;

/// `config.domains = vec![..];`
struct List {
    module: Vec<String>,
    file: PathBuf,
    /// What the field belongs to: `config`.
    receiver: Option<String>,
    /// What is inside of the brackets.
    body: Range<usize>,
    items: Vec<String>,
}

/// Finds `domains = vec![..]` or `domains: vec![..]`.
fn find_list(tokens: TokenStream, field: &str) -> Option<List> {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let text = |index: usize| tokens.get(index).map(ToString::to_string).unwrap_or_default();
    for (index, token) in tokens.iter().enumerate() {
        let TokenTree::Group(group) = token else { continue };
        let is_list = index >= 4
            && text(index - 4) == field
            && ["=", ":"].contains(&text(index - 3).as_str())
            && text(index - 2) == "vec"
            && text(index - 1) == "!";
        if is_list {
            let items: Vec<TokenTree> = group.stream().into_iter().collect();
            let items = items.split(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == ','));
            let items = items.map(|item| compact(item.to_vec())).filter(|item| !item.is_empty());
            return Some(List {
                module: vec![],
                file: PathBuf::new(),
                receiver: (index >= 6 && text(index - 5) == ".").then(|| text(index - 6)),
                body: group.span_open().byte_range().end..group.span_close().byte_range().start,
                items: items.collect(),
            });
        }
        if let Some(found) = find_list(group.stream(), field) {
            return Some(found);
        }
    }
    None
}
fn list(project: &Project, field: &str) -> Result<Option<List>> {
    for module in project.modules()?.iter().filter(|module| !module.is_inline()) {
        let text = project.read(&module.file)?;
        if !text.contains(field) {
            continue;
        }
        let tokens = text.parse::<TokenStream>().ok();
        if let Some(list) = tokens.and_then(|tokens| find_list(tokens, field)) {
            return Ok(Some(List {
                module: module.path.clone(),
                file: module.file.clone(),
                ..list
            }));
        }
    }
    Ok(None)
}

/// The module with the settings.
pub fn module(project: &Project) -> Result<Option<Vec<String>>> {
    Ok(list(project, "domains")?.map(|list| list.module))
}
/// Adds a domain to `Config::domains`, unless it is there.
pub fn add_domain(project: &mut Project, domain: &Name) -> Result<()> {
    if let Some(list) = list(project, "domains")? {
        // `DomainRef::of::<crate::support::Support>()`
        let path = |item: &str| Some(item.split_once('<')?.1.rsplit_once('>')?.0.to_owned());
        let mut names = list.items.iter().filter_map(|item| path(item));
        if names.any(|path| project.resolve(&list.module, &path).as_ref() == Some(domain)) {
            return Ok(());
        }
    }
    let path = crate_path(project, domain)?;
    add(project, "domains", &format!("ash::DomainRef::of::<{path}>()"))
}
fn crate_path(project: &Project, name: &Name) -> Result<String> {
    Ok(project.local_item(name)?.to_string())
}
/// Adds a short name for a type to `Config::custom_types`.
pub fn add_custom_type(project: &mut Project, short_name: &str, type_: &Name) -> Result<()> {
    let start = format!("({short_name:?}.into(),");
    if let Some(list) = list(project, "custom_types")?
        && list.items.iter().any(|item| item.starts_with(start.as_str()))
    {
        return Ok(());
    }
    let path = crate_path(project, type_)?;
    let item = format!("{start} ash::TypeRef::of::<{path}>())");
    add(project, "custom_types", &item)
}
/// Adds a custom expression to `Config::custom_expressions`.
pub fn add_custom_expression(project: &mut Project, expression: &Name) -> Result<()> {
    let path = crate_path(project, expression)?;
    add(project, "custom_expressions", &format!("&{path}"))
}

/// Adds an item to a list. When it is not assigned yet, that is done after the one of the domains.
fn add(project: &mut Project, field: &str, item: &str) -> Result<()> {
    let compact_item: String = item.split_whitespace().collect();
    if let Some(list) = list(project, field)? {
        if list.items.contains(&compact_item) {
            return Ok(());
        }
        let text = project.read(&list.file)?;
        let edit = add_to_list(&text, &list.body, item);
        let text = break_lines(&apply(&text, vec![edit]), field);
        project.files.write(list.file, text);
        return Ok(());
    }
    if field != "domains"
        && let Some(List { file, receiver: Some(receiver), body, .. }) = list(project, "domains")?
    {
        let text = project.read(&file)?;
        if let Some(end) = text[body.end..].find(';') {
            let indent = indentation(&text, body.start);
            let code = format!("\n{indent}{receiver}.{field} = vec![{item}];");
            let text = apply(&text, vec![Edit::insert(body.end + end + 1, &code)]);
            project.files.write(file, break_lines(&text, field));
            return Ok(());
        }
    }
    project.notice(format!(
        "Add this to the configuration of Ash:\n\n    config.{field} = vec![{item}];"
    ));
    Ok(())
}
/// Puts the items of a list on lines of their own when it is long.
fn break_lines(text: &str, field: &str) -> String {
    let list = text.parse().ok().and_then(|tokens| find_list(tokens, field));
    let Some(List { body, .. }) = list else { return text.to_owned() };
    let content = &text[body.clone()];
    if content.contains('\n') || content.len() <= 60 {
        return text.to_owned();
    }
    let indent = indentation(text, body.start);
    let items = split_at_commas(content).into_iter();
    let items: String = items.map(|item| format!("\n{indent}    {item},")).collect();
    apply(text, vec![Edit { range: body, text: format!("{items}\n{indent}") }])
}
/// Splits at the commas that are not inside of parentheses.
fn split_at_commas(text: &str) -> Vec<&str> {
    let mut depth = 0;
    let parts = text.split(|c| {
        depth += i32::from(matches!(c, '(' | '[' | '{')) - i32::from(matches!(c, ')' | ']' | '}'));
        c == ',' && depth == 0
    });
    parts.map(str::trim).filter(|part| !part.is_empty()).collect()
}

/// Finds all domains, and adds the ones that are missing in `Config::domains`. Returns all of them.
pub fn set_domains(project: &mut Project) -> Result<Vec<Name>> {
    let mut domains = domain::list_domains(project)?;
    domains.sort();
    for domain in &domains {
        add_domain(project, domain)?;
    }
    Ok(domains)
}
