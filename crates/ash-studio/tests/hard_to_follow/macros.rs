//! Imports next to a prelude, items in bodies, and what macros of the standard library make.

use crate::take;
use ash::prelude::*;

domain! { pub Yard; resources { resource Gate } }
resource! {
    pub Gate, domain: Yard, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions {
        action :g1_prelude_then_glob, :integer { run |_, _| g1::go(&crate::macros::booths::Booth) }
        action :g2_only_glob, :integer { run |_, _| g2::go(&crate::macros::booths::Booth) }
        action :g3_function_by_glob, :integer { run |_, _| g3::go() }
        action :g4_glob_then_prelude, :integer { run |_, _| g4::go(&crate::macros::booths::Booth) }
        action :g5_plain_reexport, :integer { run |_, _| g5::go() }
        action :g6_const_block_impl, :integer { run |_, _| Hidden.shut_it() }
        action :g7_self_target_only, :integer { run |_, _| Ok(1) }
        action :g8_macro_in_method, :integer { run |_, _| Hidden.with_macro() }
        action :g9_copy_from, :integer { run |_, _| crate::execute("COPY wallets FROM STDIN") }
        action :h1_default_derived, :integer { run |_, _| { let _all = Shop3::default(); Ok(1) } }
        action :h2_unwrap_own_common, :integer { run |_, _| extractor(axum::extract::State(App { box_: Outbox })) }
        update :h3_change_closure { accept []  require_atomic? false  change |changeset, _| changeset.drain_wallet() }
        update :h4_change_function { accept []  require_atomic? false  change drain_by_function }
    }
}
pub mod booths {
    pub struct Booth;
    impl Booth {
        pub fn shut(&self) -> ash::Result<ash::Value> {
            crate::take()
        }
    }
    pub fn free() -> ash::Result<ash::Value> {
        crate::take()
    }
}
mod g1 {
    use crate::macros::booths::*;
    use ash::prelude::*;
    pub fn go(booth: &Booth) -> Result<Value> {
        booth.shut()
    }
}
mod g2 {
    use crate::macros::booths::*;
    pub fn go(booth: &Booth) -> ash::Result<ash::Value> {
        booth.shut()
    }
}
mod g3 {
    use crate::macros::booths::*;
    use ash::prelude::*;
    pub fn go() -> Result<Value> {
        free()
    }
}
mod g4 {
    use crate::macros::booths::*;
    use ash::prelude::*;
    pub fn go(booth: &Booth) -> Result<Value> {
        booth.shut()
    }
}
mod deep {
    pub use crate::macros::deep::inner::pour;
    pub mod inner {
        pub fn pour() -> ash::Result<ash::Value> {
            crate::take()
        }
    }
}
mod g5 {
    use crate::macros::deep::*;
    pub fn go() -> ash::Result<ash::Value> {
        pour()
    }
}
struct Hidden;
trait ShutIt {
    fn shut_it(&self) -> Result<Value>;
}
const _: () = {
    impl ShutIt for Hidden {
        fn shut_it(&self) -> Result<Value> {
            take()
        }
    }
};
impl Hidden {
    fn with_macro(&self) -> Result<Value> {
        macro_rules! step {
            () => {
                take()?
            };
        }
        step!();
        Ok(1.into())
    }
}
struct Rates(i64);
impl Default for Rates {
    fn default() -> Rates {
        let _ = take();
        Rates(1)
    }
}
#[derive(Default)]
struct Shop3 {
    rates: Rates,
}
#[derive(Clone)]
struct App {
    box_: Outbox,
}
#[derive(Clone)]
struct Outbox;
impl Outbox {
    fn push(&self, _: i64) -> Result<Value> {
        take()
    }
}
fn extractor(axum::extract::State(app): axum::extract::State<App>) -> Result<Value> {
    app.box_.push(1)
}
trait ChangesetExt {
    fn drain_wallet(self) -> Changeset;
}
impl ChangesetExt for Changeset {
    fn drain_wallet(self) -> Changeset {
        let _ = take();
        self
    }
}
fn drain_by_function(changeset: Changeset, _: &Context) -> Changeset {
    changeset.drain_wallet()
}
