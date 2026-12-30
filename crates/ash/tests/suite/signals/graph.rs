//! Tests of the map of signals.

use super::SignalsDomain;
use ash::prelude::*;
use ash::resource::SignalListener;
use ash::signals;
use ash::signals::{Delivery, DeliveryContext, graph};
use ash::value::StructValue;
use std::sync::Arc;

signals! {
    GraphSignals {
        signal :order_placed {
            description "An order was placed."
            argument :order_id, :uuid, allow_nil?: false
            argument :customer_id, :uuid
        }
        signal :order_shipped {
            phase :after_transaction
            argument :order_id, :uuid, allow_nil?: false
        }
        signal :points_awarded { argument :customer_id, :uuid }
        signal :unused {}
    }
}
struct JobDelivery {
    queue: &'static str,
}
impl Delivery for JobDelivery {
    fn key(&self) -> Value {
        Value::tuple([Value::atom("JobDelivery"), Value::from(self.queue)])
    }
    fn deliver(
        &self,
        _: &[StructValue],
        _: &[Arc<SignalListener>],
        _: &DeliveryContext,
    ) -> Result<()> {
        Ok(())
    }
}

resource! {
    Order, domain: SignalsDomain, data_layer: Ets, name: "SignalsGraph.Order";
    attributes {
        uuid_primary_key :id
        attribute :customer_id, :uuid, public?: true
        attribute :status, :atom, public?: true
    }
    actions {
        defaults [:read]
        create :place {
            accept [:customer_id]
            emit GraphSignals, :order_placed, fields: [order_id: :id]
        }
        create :import {
            accept [:customer_id]
            emit GraphSignals, :order_placed {
                dynamic? true
                description "When the imported order is already paid.\nUnpaid orders are placed when they are paid.\n"
            }
        }
        update :ship {
            accept [:status]
            require_atomic? false
            emit GraphSignals, :order_shipped {
                phase :after_transaction
                fields [order_id: :id]
                where [changing(:status)]
            }
        }
    }
}
// Emits like `Order.place`, from more than one action.
resource! {
    Cart, domain: SignalsDomain, data_layer: Ets, name: "SignalsGraph.Cart";
    attributes { uuid_primary_key :id }
    actions {
        defaults [:read]
        create :check_out { emit GraphSignals, :order_placed, fields: [order_id: :id] }
        create :reorder { emit GraphSignals, :order_placed, fields: [order_id: :id] }
    }
}
// Listens, and emits in turn.
resource! {
    Account, domain: SignalsDomain, data_layer: Ets, name: "SignalsGraph.Account";
    attributes {
        uuid_primary_key :id
        attribute :customer_id, :uuid, public?: true
    }
    signals_in {
        from GraphSignals {
            on :order_placed, :award_points, get_by: [customer_id: :customer_id]
        }
    }
    actions {
        defaults [:read]
        update :award_points { emit GraphSignals, :points_awarded }
    }
}
resource! {
    Receipt, domain: SignalsDomain, data_layer: Ets, name: "SignalsGraph.Receipt";
    attributes {
        uuid_primary_key :id
        attribute :order_id, :uuid, public?: true
    }
    signals_in {
        from GraphSignals {
            on :order_placed, :send_receipt {
                action :create
                delivery (JobDelivery { queue: "mailers" })
            }
        }
    }
    actions { defaults [:read, create: [:order_id]] }
}
resource! {
    Shipment, domain: SignalsDomain, data_layer: Ets, name: "SignalsGraph.Shipment";
    attributes { uuid_primary_key :id }
    signals_in {
        from GraphSignals {
            on :order_shipped, :track, batch?: true, description: "Tracks shipments in bulk."
            on :points_awarded, :notify_customer, action: :track
        }
    }
    actions {
        defaults [:read]
        action :track {
            argument :signals, {:array, :term}
            argument :signal, :term
            run |_input, _context| Ok(())
        }
    }
}

fn entries() -> Vec<graph::Entry> {
    Order::resource();
    Cart::resource();
    Account::resource();
    Receipt::resource();
    Shipment::resource();
    graph::build(Some(&[GraphSignals::definition()]))
}

#[test]
fn text() {
    let expected = format!(
        "{}\n{}",
        GraphSignals::NAME,
        r#"
  :order_placed (after_action)
    An order was placed.
    emitted by:
      SignalsGraph.Cart
        :check_out        create
        :reorder          create
      SignalsGraph.Order
        :place            create
        :import           create  dynamic
          When the imported order is already paid.
          Unpaid orders are placed when they are paid.
    listened to by:
      SignalsGraph.Account
        :award_points     update
      SignalsGraph.Receipt
        :send_receipt     create  action: :create, delivery: JobDelivery

  :order_shipped (after_transaction)
    emitted by:
      SignalsGraph.Order
        :ship             update  conditional
    listened to by:
      SignalsGraph.Shipment
        :track            action  batch
          Tracks shipments in bulk.

  :points_awarded (after_action)
    emitted by:
      SignalsGraph.Account
        :award_points     update
    listened to by:
      SignalsGraph.Shipment
        :notify_customer  action  action: :track

  :unused (after_action)
    emitted by:
      (none)
    listened to by:
      (none)
"#
    );
    assert_eq!(graph::text(&entries()), expected);
}

#[test]
fn mermaid() {
    let expected = r#"flowchart LR
  subgraph r0["SignalsGraph.Account"]
    a0["award_points"]
  end
  subgraph r1["SignalsGraph.Cart"]
    a1["check_out<br/>reorder"]
  end
  subgraph r2["SignalsGraph.Order"]
    a2["import"]
    a3["place"]
    a4["ship"]
  end
  subgraph r3["SignalsGraph.Receipt"]
    a5["create"]
  end
  subgraph r4["SignalsGraph.Shipment"]
    a6["track"]
  end
  subgraph m0["MODULE"]
    s0{{"order_placed"}}
    s1{{"order_shipped<br/>(after_transaction)"}}
    s2{{"points_awarded"}}
    s3{{"unused"}}
  end
  a1 --> s0
  a3 --> s0
  a2 -->|"dynamic"| s0
  s0 --> a0
  s0 -.->|"send_receipt via JobDelivery"| a5
  a4 -->|"conditional"| s1
  s1 --> a6
  a0 --> s2
  s2 -->|"notify_customer"| a6
"#
    .replace("MODULE", GraphSignals::NAME);
    assert_eq!(graph::mermaid(&entries()), expected);
}
