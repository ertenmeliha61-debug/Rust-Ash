use crate::attachment::{Address, is_attachment};
use crate::change::{RemoveOld, StoreFile};
use crate::words;
use ash::describe::ActionDescription;
use ash::resource::transformers::Transformer;
use ash::resource::verifiers::Verifier;
use ash::resource::{
    Accept, Action, ActionStep, ActionType, CalculationDef, ChangeDef, Extension, Filterable,
    ResourceDsl,
};
use ash::{Atom, Resource, Result, atom};

/// The extension for resources with files, which are attributes of the type [`Attachment`](crate::Attachment).
///
/// * Files that were replaced or whose record was destroyed are removed, after the transaction was committed.
/// * An attribute `photo` gets a calculation `photo_url`: a link that works for ten minutes. It is public when the
///   attribute is. A calculation or attribute of your own with this name is left alone.
/// * Ash Studio shows what actions do with files.
///
/// The rules for a file, such as its size, belong to the action that takes it: [`store_file`](crate::store_file).
#[derive(Clone, Copy, Debug)]
pub struct Files;
impl Extension for Files {
    fn name(&self) -> Atom {
        atom!("Ash.Files.Files")
    }
    fn transformers(&self) -> Vec<&'static dyn Transformer> {
        vec![&AddFiles]
    }
    fn verifiers(&self) -> Vec<&'static dyn Verifier> {
        vec![&StoresFit]
    }
    fn describe_action(&self, resource: Resource, action: &Action) -> ActionDescription {
        let stores = StoreFile::all(resource, action.name);
        let description = stores.iter().fold(ActionDescription::default(), |description, store| {
            description.feature(words::stores(store, resource))
        });
        let is_stored = |name: &Atom| stores.iter().any(|store| store.attribute == *name);
        let is_accepted = |name: &Atom| accepts(action, *name);
        let is_touched = |name: &Atom| match action.type_ {
            ActionType::Update => is_stored(name) || is_accepted(name),
            ActionType::Destroy => !action.soft || is_stored(name) || is_accepted(name),
            _ => false,
        };
        let files = resource.attributes().iter().filter(|a| is_attachment(&a.type_));
        let touched: Vec<Atom> = files.map(|attribute| attribute.name).filter(is_touched).collect();
        match words::removes(resource, action, &touched) {
            Some(feature) => description.feature(feature),
            None => description,
        }
    }
}
fn accepts(action: &Action, attribute: Atom) -> bool {
    match &action.accept {
        Some(Accept::Names(names)) => names.contains(&attribute),
        Some(Accept::All) => true,
        None => false,
    }
}

struct AddFiles;
impl Transformer for AddFiles {
    fn transform(&self, dsl: &mut ResourceDsl) -> Result<()> {
        let files: Vec<_> =
            dsl.attributes.iter().filter(|a| is_attachment(&a.type_)).cloned().collect();
        for attribute in &files {
            let name = Atom::new(&format!("{}_url", attribute.name));
            if dsl.attributes.iter().any(|other| other.name == name) {
                continue;
            }
            let mut link = CalculationDef::new(name, "string", Address(attribute.name));
            link.public = attribute.public;
            link.sensitive = attribute.sensitive;
            link.labels = words::link_labels(&attribute.labels);
            link.description = Some("Works for ten minutes".to_owned());
            (link.filterable, link.sortable) = (Filterable::No, false);
            dsl.push_new(link);
        }
        let names: Vec<Atom> = files.iter().map(|attribute| attribute.name).collect();
        if names.is_empty() {
            return Ok(());
        }
        for action in &mut dsl.actions {
            let stores = action.steps.iter().any(|step| match step {
                ActionStep::Change(change) => {
                    change.change.as_any().is_some_and(|change| change.is::<StoreFile>())
                }
                _ => false,
            });
            // The file that it replaces has to be found first.
            if stores || names.iter().any(|name| accepts(action, *name)) {
                action.require_atomic = false;
            }
            if matches!(action.type_, ActionType::Update | ActionType::Destroy) {
                action.steps.push(ActionStep::Change(ChangeDef::new(RemoveOld(names.clone()))));
            }
        }
        Ok(())
    }
}

struct StoresFit;
impl Verifier for StoresFit {
    fn verify(&self, resource: Resource) -> Result<()> {
        let has_files = resource.attributes().iter().any(|a| is_attachment(&a.type_));
        for action in resource.actions() {
            let changes = matches!(action.type_, ActionType::Update | ActionType::Destroy);
            let removes = || {
                let mut own = action.changes().filter_map(|change| change.change.as_any());
                own.any(|change| change.is::<RemoveOld>())
            };
            if has_files && changes && !removes() {
                let problem = "comes from another extension. Put `Files` after it in `extensions`, or \
                               its old files would stay";
                return Err(resource.error(&["actions", action.name.as_str()], problem));
            }
            for store in StoreFile::all(resource, action.name) {
                let problem = store.problem(resource).or_else(|| {
                    let argument = action.argument(store.argument);
                    let is_fine = argument
                        .is_some_and(|a| a.type_.is("file") || a.type_.is("string"));
                    (!is_fine).then(|| {
                        format!(
                            "`store_file` needs an `argument :{}, :file`, or `:string` for the ticket of a \
                             file that was sent before",
                            store.argument
                        )
                    })
                });
                if let Some(problem) = problem {
                    return Err(resource.error(&["actions", action.name.as_str()], problem));
                }
            }
        }
        Ok(())
    }
}
