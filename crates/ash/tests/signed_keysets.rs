//! Keyset pagination with a signing secret. A test binary of its own, because the secret is part of
//! the configuration of the whole process.

use ash::page::{Page, PageOpts, PageRequest};
use ash::prelude::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::sync::{Mutex, MutexGuard, PoisonError};

#[path = "differential/keysets/mod.rs"]
mod keysets;

/// Every test has a configuration of its own.
fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

domain! {
    pub SignedDomain;
    resources { resource SignedPost }
}
resource! {
    pub SignedPost, domain: SignedDomain, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :data, :term, public?: true
        attribute :secret, :string
    }
    actions { read :read { primary? true  pagination { keyset? true  required? false } } }
}

fn first_page(sort: &str) -> Page {
    let query = Query::new(SignedPost::resource()).sort([sort, "id"]);
    ash::read(query, Opts::new().page(PageOpts::new().limit(2))).unwrap().into_page().unwrap()
}

#[test]
fn every_field_can_be_sorted_on_and_nothing_is_shown() {
    let _alone = alone();
    ash::config::update(|config| config.keyset_signing_secret = Some(b"test secret".to_vec()));
    for index in 0..5 {
        let input = map! { data: list![index % 2, "x"], secret: format!("hidden {}", index % 3) };
        ash::seed::seed(SignedPost, input, ()).unwrap();
    }
    for sort in ["data", "secret"] {
        let mut page = first_page(sort);
        let mut count = page.len();
        while page.more {
            let keyset = Page::keyset_of(page.last().unwrap()).unwrap();
            let bytes = STANDARD.decode(keyset).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("hidden"));
            page = ash::page(&page, PageRequest::Next).unwrap();
            count += page.len();
        }
        assert_eq!(count, 5, "{sort}");
    }

    let forged = STANDARD.encode("[[1,\"x\"],\"0b6d1f0e-3c5e-4a37-9a3f-111111111111\"]");
    let query = Query::new(SignedPost::resource()).sort(["data", "id"]);
    let page = PageOpts::new().limit(2).after(forged);
    let error = ash::read(query, Opts::new().page(page)).unwrap_err();
    assert!(error.has_kind(ErrorKind::InvalidKeyset), "{error}");
}
