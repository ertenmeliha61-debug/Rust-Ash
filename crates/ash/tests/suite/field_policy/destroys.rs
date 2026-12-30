//! Records that a manual action has destroyed.

use super::*;
use ash::data_layer;

domain! { DestroysDomain; resources { resource Letter  resource Stamp } }
resource! {
    Letter, domain: DestroysDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
    ets { private? true }
    attributes {
        integer_primary_key :id, writable?: true, public?: true
        attribute :text, :string, public?: true
        attribute :owner, :integer, public?: true
        attribute :note, :string, public?: true
    }
    relationships { has_many :stamps, Stamp, public?: true }
    actions {
        defaults [:read, create: :*]
        destroy :burn {
            require_atomic? false
            manual |changeset, _context| {
                data_layer::destroy(changeset.resource, changeset).map_err(|failed| failed.error)?;
                // Not the record that was hidden from the actor.
                let mut burnt = Record::new(Letter);
                burnt.put("id", changeset.get_data("id"));
                burnt.put("text", "ashes");
                burnt.put("note", "burnt");
                Ok(burnt)
            }
        }
    }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :text { authorize_if expr(exists(stamps, true)) }
        field_policy :note { authorize_if expr(owner == ^actor(:id)) }
        field_policy :* { authorize_if always() }
    }
}
resource! {
    Stamp, domain: DestroysDomain, data_layer: Ets;
    ets { private? true }
    attributes { integer_primary_key :id, writable?: true, public?: true }
    relationships { belongs_to :letter, Letter, attribute_type: :integer, public?: true }
    actions { defaults [:read, create: :*] }
}

#[test]
fn the_fields_that_were_visible_still_are() {
    for (id, owner) in [(1, 1), (2, 2)] {
        ash::seed::seed(Letter, map! { id: id, text: "x", owner: owner, note: "y" }, ()).unwrap();
    }
    ash::seed::seed(Stamp, map! { id: 1, letter_id: 1 }, ()).unwrap();
    let burn = |id: i64| {
        let letter = ash::get(Letter, id, opts! { authorize: false }).unwrap();
        let opts = opts! { action: "burn", actor: map! { id: 1 }, return_destroyed: true };
        ash::destroy(&letter, opts).unwrap().unwrap()
    };
    let (stamped, other) = (burn(1), burn(2));
    assert_eq!((&stamped["text"], &stamped["note"]), (&"ashes".into(), &"burnt".into()));
    assert!(other["text"].is_forbidden_field());
    assert!(other["note"].is_forbidden_field());
}
