//! Buying something, which either works as a whole or leaves nothing behind.

use super::catalog::Product;
use super::sales::{Order, Payment};
use ash::FromValue;
use ash::prelude::*;
use ash::reactor::Compensation;
use bigdecimal::BigDecimal;

reactor! {
    /// Takes the products from the shelf, charges the card, and writes down the order.
    pub Checkout;

    input :lines
    input :card
    input :gift_note

    map :items {
        description "For every line of the basket"
        source input(:lines)
        get :product, Product {
            by %{id: element(:items, [:product_id])}
            fail_on_not_found? true
        }
        update :taken, Product, :take {
            description "Reserves it"
            initial result(:product)
            inputs %{quantity: element(:items, [:quantity])}
            undo :always
            undo_action :undo_take
        }
        step :item {
            description "Remembers the price of today"
            argument :product, result(:taken)
            argument :quantity, element(:items, [:quantity])
            run |arguments| {
                let product = &arguments["product"];
                Ok(map! {
                    product_id: product.field("id"),
                    unit_price: product.field("price"),
                    quantity: arguments["quantity"].clone(),
                })
            }
        }
        return :item
    }
    step :subtotal {
        description "Adds up the items"
        argument :items, result(:items)
        run |arguments| {
            let mut subtotal = BigDecimal::from(0);
            for item in arguments["items"].as_list().unwrap_or_default() {
                let price = BigDecimal::from_value(item.field("unit_price"))?;
                subtotal += price * BigDecimal::from_value(item.field("quantity"))?;
            }
            Ok(Value::decimal(subtotal))
        }
    }
    switch :shipping {
        description "Free from 50 on"
        on result(:subtotal)
        matches? |subtotal| subtotal.as_f64().is_some_and(|subtotal| subtotal >= 50.0) {
            step :free { run || Ok(Value::decimal(0)) }
            return :free
        }
        default {
            step :standard { run || Ok(Value::decimal(BigDecimal::new(490.into(), 2))) }
            return :standard
        }
    }
    step :charge {
        description "Charges the card"
        argument :card, input(:card)
        argument :subtotal, result(:subtotal)
        argument :shipping, result(:shipping)
        max_retries 2
        run |arguments, context| {
            let subtotal = BigDecimal::from_value(arguments["subtotal"].clone())?;
            let shipping = BigDecimal::from_value(arguments["shipping"].clone())?;
            charge(&arguments["card"], subtotal + shipping, context.current_try)
        }
        compensate |error| {
            // It is worth another try when only the connection was bad.
            let is_temporary = error.to_string().contains("try again");
            Ok(if is_temporary { Compensation::retry() } else { Compensation::Fail })
        }
        undo |payment| refund(&payment.field("reference"))
    }
    create :order, Order, :open {
        inputs %{
            items: result(:items),
            shipping: result(:shipping),
            gift_note: input(:gift_note),
        }
        wait_for :charge
    }
    create :payment, Payment, :record {
        inputs %{
            order_id: result(:order, [:id]),
            amount: result(:charge, [:amount]),
            reference: result(:charge, [:reference]),
        }
    }
    return :order
}

/// Stands for a payment provider.
fn charge(card: &Value, amount: BigDecimal, tries: usize) -> Result<Value> {
    match card.as_text() {
        Some("tok_declined") => Err(AshError::invalid_argument("card", "was declined")),
        Some("tok_flaky") if tries == 0 => Err("the provider is busy, try again".into()),
        _ => Ok(map! { reference: ash::uuid::generate(), amount: amount }.into()),
    }
}
pub fn refund(reference: &Value) -> Result<()> {
    println!("  giving the money back for {reference}");
    Ok(())
}
