//! Modules and imports.

use crate::take;
use ash::prelude::*;

domain! { pub Lab; resources { resource Bench } }
resource! {
    pub Bench, domain: Lab, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions {
        action :n01_nested_super, :integer { run |_, _| nested::by_super() }
        action :n02_nested_crate, :integer { run |_, _| nested::by_crate() }
        action :n03_nested_import, :integer { run |_, _| nested::by_import() }
        action :n04_type_path, :integer { run |_, _| type_path(&nested::Kiosk) }
        action :n05_type_import, :integer { run |_, _| type_import(&Kiosk) }
        action :n06_type_glob, :integer { run |_, _| type_glob(&Booth) }
        action :n07_same_name_crate, :integer { run |_, _| repay() }
        action :n08_other_name_crate, :integer { run |_, _| repay_other() }
        action :n09_polluted_glob, :integer { run |_, _| polluted(&Stand) }
        action :n10_typed_input, :integer { run typed_input }
        action :n11_closure_input, :integer { run |input, _| input.debit_input() }
        action :n12_pub_in_super_module, :integer { run |_, _| type_path_crate(&nested::Cart) }
        action :n13_super_twice, :integer { run |_, _| nested::by_super_import() }
    }
}
mod nested {
    use crate::take as go;
    pub fn by_super() -> ash::Result<ash::Value> {
        super::take()
    }
    pub fn by_crate() -> ash::Result<ash::Value> {
        crate::take()
    }
    pub fn by_import() -> ash::Result<ash::Value> {
        go()
    }
    pub fn by_super_import() -> ash::Result<ash::Value> {
        super::super::take()
    }
    pub struct Kiosk;
    impl Kiosk {
        pub fn shut(&self) -> ash::Result<ash::Value> {
            crate::take()
        }
    }
    pub struct Cart;
    impl Cart {
        pub fn shut(&self) -> ash::Result<ash::Value> {
            super::take()
        }
    }
}
use nested::Kiosk;
fn type_path(kiosk: &nested::Kiosk) -> Result<Value> {
    kiosk.shut()
}
fn type_path_crate(cart: &nested::Cart) -> Result<Value> {
    cart.shut()
}
fn type_import(kiosk: &Kiosk) -> Result<Value> {
    kiosk.shut()
}
mod booths {
    pub struct Booth;
    impl Booth {
        pub fn shut(&self) -> ash::Result<ash::Value> {
            crate::take()
        }
    }
}
use booths::*;
fn type_glob(booth: &Booth) -> Result<Value> {
    booth.shut()
}
mod repay {
    pub fn repay() -> ash::Result<ash::Value> {
        crate::take()
    }
}
use repay::repay;
mod repaying {
    pub fn repay_other() -> ash::Result<ash::Value> {
        crate::take()
    }
}
use repaying::repay_other;
mod kinds {
    pub use crate::imports::stands::faults::*;
    pub struct Unused;
}
mod stands {
    pub mod faults {
        pub struct Fault;
    }
    pub struct Stand;
    impl Stand {
        pub fn shut(&self) -> ash::Result<ash::Value> {
            crate::take()
        }
    }
}
use kinds::*;
use stands::*;
fn polluted(stand: &Stand) -> Result<Value> {
    stand.shut()
}
trait DebitInput {
    fn debit_input(&self) -> Result<Value>;
}
impl DebitInput for ActionInput {
    fn debit_input(&self) -> Result<Value> {
        take()
    }
}
fn typed_input(input: &ActionInput, _: &Context) -> Result<Value> {
    input.debit_input()
}
