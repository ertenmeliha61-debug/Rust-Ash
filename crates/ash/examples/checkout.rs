//! A checkout that reverts everything it did when a part of it fails.
//!
//! Run it with `cargo run --example checkout`.

use ash::prelude::*;
use ash::reactor::Compensation;

domain! {
    pub Shop;
    resources {
        resource Item {
            define :stock_up, action: :create, args: [:name, :stock]
            define :list_items, action: :read
        }
        resource Order { define :list_orders, action: :read }
    }
}
resource! {
    /// Something to buy.
    pub Item, domain: Shop, data_layer: Ets;

    attributes {
        uuid_primary_key :id
        attribute :name, :string, allow_nil?: false, public?: true
        attribute :stock, :integer, default: 0, constraints: [min: 0], public?: true
    }
    actions {
        defaults [:read, create: :*]
        update :take { accept []  change atomic_update(:stock, expr(stock - 1)) }
        update :put_back {
            accept []
            argument :changeset, :struct
            change atomic_update(:stock, expr(stock + 1))
        }
    }
}
resource! {
    /// What somebody bought.
    pub Order, domain: Shop, data_layer: Ets;

    attributes {
        uuid_primary_key :id
        attribute :customer, :string, allow_nil?: false, public?: true
        attribute :payment, :string, public?: true
    }
    relationships { belongs_to :item, Item, allow_nil?: false, public?: true }
    actions {
        defaults [:read, create: [:customer, :payment, :item_id]]
        action :checkout, :struct {
            constraints [instance_of: Order]
            argument :item, :string, allow_nil?: false
            argument :customer, :string, allow_nil?: false
            run reactor(Checkout)
        }
    }
    code_interface { define :checkout, args: [:item, :customer] }
}

reactor! {
    /// Takes an item out of the stock, charges the customer, and creates the order.
    pub Checkout;

    input :item
    input :customer

    get :found, Item { by %{name: input(:item)}  fail_on_not_found? true }
    update :taken, Item, :take {
        initial result(:found)
        undo :always
        undo_action :put_back
    }
    step :payment {
        argument :customer, input(:customer)
        wait_for :taken
        max_retries 2
        run |arguments, context| {
            println!("  charging {} (try {})", arguments["customer"], context.current_try + 1);
            match arguments["customer"].as_str() {
                Some("Biff") => Err("the card was declined".into()),
                _ => Ok("paid"),
            }
        }
        compensate |_error| Ok(Compensation::retry())
        undo |payment| {
            println!("  giving the money back: {payment}");
            Ok(())
        }
    }
    create :order, Order {
        inputs %{
            customer: input(:customer),
            item_id: result(:taken, [:id]),
            payment: result(:payment),
        }
    }
}

fn main() -> Result<()> {
    Shop::stock_up("DeLorean", 2, (), ())?;
    for customer in ["Marty", "Biff"] {
        println!("{customer}:");
        match Order::checkout("DeLorean", customer, (), ()) {
            Ok(order) => println!("  ordered {}", order.field("id")),
            Err(error) => {
                println!("  failed: {}", error.leaves()[0].get_message().unwrap_or_default());
            }
        }
        println!("  {} left", Shop::list_items((), ())?[0]["stock"]);
    }
    assert_eq!(Shop::list_orders((), ())?.len(), 1);
    Ok(())
}
