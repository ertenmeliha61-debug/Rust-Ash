//! What resources, fields and values are called in sentences for people.

use ash::describe::Said;
use ash::{Atom, Labels, Resource};

/// The labels, or the name in the code when there are none.
pub(crate) fn said(labels: &Labels, name: Atom) -> Said {
    match labels.is_empty() {
        true => {
            Said::new("{name}", "{name}", "{name}", "{name}", "{name}").with("name", name.as_str())
        }
        false => Said::named(labels.clone()),
    }
}
/// `Order`, or what it is called with labels.
pub(crate) fn of_resource(resource: Resource) -> Said {
    let name = resource.name();
    let last = name.as_str().rsplit('.').next().unwrap_or_default();
    said(&resource.def().dsl.labels, Atom::new(last))
}
pub(crate) fn of_field(resource: Resource, field: Atom) -> Said {
    let labels = resource.attribute(field).map(|attribute| attribute.labels.clone());
    said(&labels.unwrap_or_default().or_usual(field.as_str()), field)
}

/// `a, b and c`
pub(crate) fn all_of(names: impl IntoIterator<Item = Said>) -> Said {
    join(names, Said::new("{a}·{b}", "{a}・{b}", "{a} and {b}", "{a}、{b}", "{a}、{b}"))
}
/// `a or b`
pub(crate) fn one_of(names: impl IntoIterator<Item = Said>) -> Said {
    join(names, Said::new("{a}·{b}", "{a}・{b}", "{a} or {b}", "{a}、{b}", "{a}、{b}"))
}
fn join(names: impl IntoIterator<Item = Said>, both: Said) -> Said {
    let mut names: Vec<Said> = names.into_iter().collect();
    let Some(last) = names.pop() else { return Said::new("", "", "", "", "") };
    let comma = Said::new("{a}·{b}", "{a}・{b}", "{a}, {b}", "{a}、{b}", "{a}、{b}");
    let first = names.into_iter().reduce(|a, b| comma.clone().with("a", a).with("b", b));
    match first {
        Some(first) => both.with("a", first).with("b", last),
        None => last,
    }
}
