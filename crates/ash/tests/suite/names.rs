//! Names in definitions that do not exist: which of them are found, and where that is said to be.

use ash::prelude::*;

domain! { pub NamesDomain; resources { allow_unregistered? true } }
resource! {
    pub Team, domain: NamesDomain, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    relationships { has_many :members, Member }
    actions { defaults [:read] }
}
resource! {
    pub Member, domain: NamesDomain, data_layer: Ets;
    attributes { uuid_primary_key :id  attribute :owner, :string, public?: true }
    relationships { belongs_to :team, Team, public?: true }
    calculations {
        calculate :greeting, :string, expr("Hello " <> ^arg(:name)) { argument :name, :string }
    }
    aggregates { count :member_count, [:team, :members] }
    actions { defaults [:read] }
}

/// The problems of a resource that is like `Member`, apart from what is given.
fn problems(resource: Resource) -> (Vec<String>, Vec<String>) {
    let report = resource.verification();
    let errors = report.errors.iter().map(|error| error.message_text()).collect();
    (errors, report.warnings.clone())
}
macro_rules! member {
    ($name:ident, { $($sections:tt)* }) => {{
        resource! {
            pub $name, domain: NamesDomain, data_layer: Ets, authorizers: [PolicyAuthorizer];
            attributes { uuid_primary_key :id  attribute :owner, :string, public?: true }
            relationships { belongs_to :team, Team, public?: true }
            $($sections)*
        }
        problems($name::resource())
    }};
}
#[track_caller]
fn assert_only(found: &[String], parts: &[&str]) {
    assert_eq!(found.len(), parts.len(), "{found:#?}");
    for (found, part) in found.iter().zip(parts) {
        assert!(found.contains(part), "expected {part:?} in: {found}");
    }
}

#[test]
fn wrong_names_in_policies_are_found() {
    let (errors, warnings) = member!(Policies, {
        actions { defaults [:read, update: :*]  update :archive { argument :why, :string } }
        policies {
            policy action_type(:read) { authorize_if expr(ownr == ^actor(:name)) }
            policy action_type(:read) { authorize_if relates_to_actor_via(:teem) }
            policy action(:archiv) { description "Nobody archives"  forbid_if always() }
            policy action(:archive) {
                forbid_if changing_attributes([:role])
                authorize_if expr(^arg(:why) == "old")
                authorize_if expr(^arg(:whyy) == "old")
            }
        }
    });
    assert_only(
        &errors,
        &[
            "there is no field `ownr` on `suite::names::Policies`. Did you mean `owner`?",
            "there is no relationship `teem` on `suite::names::Policies`. Did you mean `team`?",
        ],
    );
    // Where to look
    assert!(
        errors[0].contains("policies:\n  The policy at crates/ash/tests/suite/names.rs:"),
        "{errors:?}"
    );
    assert_only(
        &warnings,
        &[
            "there is no action `archiv` on `suite::names::Policies`. Did you mean `archive`? \
             Without it, this never applies.",
            "there is no attribute `role` on `suite::names::Policies`. Without it, this never applies.",
            "there is no argument `whyy`. Did you mean `why`?",
        ],
    );
    assert!(warnings[0].contains("The policy \"Nobody archives\" at "), "{warnings:?}");
}

#[test]
fn wrong_names_in_expressions_are_found_at_any_depth() {
    let (errors, warnings) = member!(Expressions, {
        actions {
            defaults [:read]
            read :mine { filter expr(team.nme == "a" and exists(team.members, ownr == parent(owne))) }
            read :good {
                filter expr(
                    exists(team.members, owner == parent(owner))
                        and count(team.members, query: [filter: expr(owner == "b")]) > 1
                        and team.id == team_id
                        and is_nil(team)
                        and string_downcase(owner) == "x"
                )
            }
            read :counted { filter expr(count(team.members, query: [filter: expr(onwer == "b")]) > 1) }
        }
        calculations {
            calculate :shout, :string, expr(string_upcse(owner) <> ^arg(:mark)) {
                argument :mrk, :string
            }
            calculate :fine, :string, expr(owner <> shout(mrk: "!"))
        }
        policies { policy always() { authorize_if always() } }
    });
    assert_only(
        &errors,
        &[
            "there is no function or calculation `string_upcse`",
            "there is no field `nme` on `suite::names::Team`. Did you mean `name`?",
            "there is no field `ownr` on `suite::names::Member`. Did you mean `owner`?",
            "there is no field `owne` on `suite::names::Expressions`. Did you mean `owner`?",
            "there is no field `onwer` on `suite::names::Member`. Did you mean `owner`?",
        ],
    );
    assert_only(&warnings, &["there is no argument `mark`. Did you mean `mrk`?"]);
}

#[test]
fn wrong_names_in_validations_and_changes_are_found() {
    let (errors, warnings) = member!(Steps, {
        actions {
            defaults [:read]
            update :rename {
                require_atomic? false
                argument :name, :string
                validate present([:name, :owner, :team])
                validate string_length(:nam, min: 3)
                validate confirm(:owner, :owner_again)
                change set_attribute(:ownr, "x")
                change relate_actor(:tem)
                change prevent_change(:secret)
                change atomic_update(:owner, expr(owner <> suffix)), where: [action_is(:renam)]
            }
        }
        policies { policy always() { authorize_if always() } }
    });
    assert_only(
        &errors,
        &[
            "there is no attribute or argument `nam` on `suite::names::Steps`. Did you mean `name`?",
            "there is no attribute or argument `owner_again`",
            "there is no attribute `ownr` on `suite::names::Steps`. Did you mean `owner`?",
            "there is no relationship `tem` on `suite::names::Steps`. Did you mean `team`?",
            "there is no field `suffix` on `suite::names::Steps`",
        ],
    );
    assert_only(
        &warnings,
        &["there is no attribute `secret`", "there is no action `renam` on `suite::names::Steps`"],
    );
}

domain! {
    pub NamesShared;
    resources { resource Alpha  resource Beta }
    policies {
        // Only one of the resources has the action, which is fine.
        policy action(:close) { forbid_if always() }
        policy action(:opn) { forbid_if always() }
        policy action_type(:read) { authorize_if expr(owner == ^actor(:name)) }
        policy [resource([Alpha]), action_type(:read)] { authorize_if expr(level > 1) }
    }
}
resource! {
    pub Alpha, domain: NamesShared, data_layer: Ets, authorizers: [PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :owner, :string, public?: true
        attribute :level, :integer, public?: true
    }
    actions { defaults [:read]  create :open }
    policies { policy always() { authorize_if always() } }
}
resource! {
    pub Beta, domain: NamesShared, data_layer: Ets, authorizers: [PolicyAuthorizer];
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
    actions { defaults [:read]  update :close }
    policies { policy always() { authorize_if always() } }
}

#[test]
fn policies_of_a_domain_are_about_all_of_its_resources() {
    let domain = NamesShared::domain();
    assert_only(
        &domain.verification().warnings,
        &["no resource of the domain has the action `opn`. Did you mean `open`?"],
    );
    assert_eq!(problems(Alpha::resource()), (vec![], vec![]));
    let (errors, warnings) = problems(Beta::resource());
    assert_only(&errors, &["there is no field `owner` on `suite::names::Beta`"]);
    assert!(errors[0].contains("A policy of the domain at "), "{errors:?}");
    assert_eq!(warnings, Vec::<String>::new());
    // Everything that is right has no problems.
    assert_eq!(problems(Member::resource()), (vec![], vec![]));
    assert_eq!(problems(Team::resource()), (vec![], vec![]));
}
