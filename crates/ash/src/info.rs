//! The whole application at a glance (`Ash.Info`).
//!
//! Everything here is about the [configured domains](crate::config::Config::domains). Facts about a
//! single definition are methods of [`Resource`] and [`Domain`], and the ones about
//! policies are in [`policy::info`](crate::policy::info).

pub use crate::domain::diagram::{DiagramType, mermaid_overview};
pub use crate::domain::info::{configured_domains as domains, extensions_in_use};

use crate::manifest::{Manifest, ManifestOpts};
use crate::{Domain, Resource};
use indexmap::IndexMap;

/// The resources of every domain.
pub fn domains_and_resources() -> IndexMap<Domain, &'static [Resource]> {
    domains().into_iter().map(|domain| (domain, domain.resources())).collect()
}

/// A description of everything that clients can use, see [`Manifest`].
pub fn manifest(opts: &ManifestOpts) -> Manifest {
    Manifest::generate(opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::DomainDsl;
    use crate::resource::{Action, Attribute, Extension, ResourceDsl};
    use crate::{Atom, DomainRef, atom};

    struct Nothing;
    impl Extension for Nothing {
        fn name(&self) -> Atom {
            atom!("InfoTest.Nothing")
        }
    }

    /// The only test in this binary that needs domains.
    #[test]
    fn everything_about_the_configured_domains() {
        let post = ResourceDsl::new("InfoTest.Post")
            .tap(|dsl| {
                dsl.domain = Some("InfoTest.Blog".into());
                dsl.extensions.push(&Nothing);
            })
            .add(Attribute::uuid_primary_key("id"))
            .add(Action::read("list"))
            .build()
            .unwrap();
        let blog = DomainDsl::new("InfoTest.Blog").add(post).build().unwrap();
        crate::config::update(|config| config.domains = vec![DomainRef::from(blog)]);

        assert_eq!(domains(), [blog]);
        assert_eq!(domains_and_resources()[&blog], [post]);
        let extensions = extensions_in_use();
        assert!(extensions.iter().any(|extension| extension.name() == "InfoTest.Nothing"));
        assert!(mermaid_overview(DiagramType::Class).contains("InfoTest"));
        let manifest = manifest(&ManifestOpts::new());
        assert_eq!(manifest.resources.len(), 1);
        assert_eq!(manifest.entrypoints[0].action.name, "list");
    }
}
