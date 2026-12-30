//! Completion of the `pub_sub` section.

use super::*;
use crate::resource::ResourceDsl;

/// Prepares the types of publications. A publication that is transformed by a calculation returns
/// the type of the calculation.
pub(crate) fn complete(dsl: &mut ResourceDsl) -> crate::Result<()> {
    let Some(mut pub_sub) = dsl.pub_sub.take() else {
        return Ok(());
    };
    for publication in &mut pub_sub.publications {
        let invalid = |dsl: &ResourceDsl, message: String| {
            let on = match publication.on {
                PublishOn::Action(name) => name,
                PublishOn::Type(type_) => type_.as_atom(),
            };
            dsl.error(&["pub_sub", "publish", &on], message)
        };
        match (&publication.transform, &publication.returns) {
            (Some(PublicationTransform::Calculation(name)), None) => {
                let calculation = dsl.calculations.iter().find(|c| c.name == *name);
                if let Some(calculation) = calculation.filter(|c| !c.type_.is("auto")) {
                    publication.returns = Some(calculation.type_.clone());
                    publication.constraints = calculation.constraints.clone();
                }
            }
            (None, Some(_)) => {
                let message =
                    "A `transform` option is required on publications that specify `returns`";
                return Err(invalid(dsl, message.into()));
            }
            (Some(PublicationTransform::Function(_)), Some(type_)) => {
                match crate::types::init(type_, publication.constraints.clone()) {
                    Ok(constraints) => publication.constraints = constraints,
                    Err(error) => return Err(invalid(dsl, error.to_string())),
                }
            }
            _ => {}
        }
    }
    dsl.pub_sub = Some(pub_sub);
    Ok(())
}
