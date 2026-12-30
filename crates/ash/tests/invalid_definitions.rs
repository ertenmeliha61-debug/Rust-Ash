//! `ash::tasks` with invalid definitions. They have a process of their own, since everything that
//! looks at all known domains fails when one of them is invalid.

use ash::prelude::*;
use ash::tasks::{run, run_for};

resource! {
    pub Unfinished, domain: Broken;
    attributes { uuid_primary_key :id }
    actions { create :create { accept [:missing] } }
}
resource! {
    pub AlsoUnfinished, domain: Broken;
    attributes { uuid_primary_key :id }
    actions { update :update { accept [:nothing] } }
}
domain! { pub Broken; resources { resource Unfinished  resource AlsoUnfinished } }

resource! {
    pub Post, domain: Blog;
    attributes { uuid_primary_key :id }
    relationships { belongs_to :author, Author, destination_attribute: :missing }
}
resource! {
    pub Author, domain: Blog;
    attributes { uuid_primary_key :id }
}
domain! { pub Blog; resources { resource Post  resource Author } }

#[test]
fn all_problems_are_reported() {
    ash::config::update(|config| {
        config.domains = vec![ash::DomainRef::of::<Broken>(), ash::DomainRef::of::<Blog>()];
    });
    let mut out = vec![];
    let error = run_for(&[Broken::domain(), Blog::domain()], ["verify"], &mut out).unwrap_err();
    let out = String::from_utf8(out).unwrap();
    assert!(error.to_string().contains("Found 3 errors and "), "{error}\n{out}");
    assert!(out.contains("Cannot accept [:missing]"), "{out}");
    assert!(out.contains("Cannot accept [:nothing]"), "{out}");
    assert!(out.contains("[invalid_definitions::Post]"), "{out}");
    let error = run(["verify"]).unwrap_err();
    assert!(error.to_string().contains("Found 3 errors and "), "{error}");
}
