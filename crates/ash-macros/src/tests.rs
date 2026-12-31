//! The errors for wrong input. What correct input expands to is tested in the `ash` crate.

use crate::{domain, entity, expr, reactor, resource, types};
use proc_macro2::{TokenStream, TokenTree};
use syn::parse::{ParseStream, Parser};

fn collect(tokens: TokenStream, messages: &mut Vec<String>) {
    let mut expected = false;
    for token in tokens {
        match token {
            TokenTree::Ident(ident) if ident == "compile_error" => expected = true,
            TokenTree::Group(group) => {
                if std::mem::take(&mut expected) {
                    let text: syn::LitStr = syn::parse2(group.stream()).unwrap();
                    messages.push(text.value());
                } else {
                    collect(group.stream(), messages);
                }
            }
            _ => {}
        }
    }
}
fn errors(expand: fn(ParseStream) -> syn::Result<TokenStream>, input: &str) -> Vec<String> {
    entity::take_errors();
    let mut messages = vec![];
    match expand.parse_str(input) {
        Ok(tokens) => collect(tokens, &mut messages),
        Err(error) => {
            collect(entity::take_errors(), &mut messages);
            messages.push(error.to_string());
        }
    }
    messages
}
#[track_caller]
fn assert_error(messages: Vec<String>, parts: &[&str]) {
    assert_eq!(messages.len(), 1, "expected one error, got: {messages:#?}");
    for part in parts {
        assert!(messages[0].contains(part), "expected `{part}` in: {}", messages[0]);
    }
}
#[track_caller]
fn resource_error(body: &str, parts: &[&str]) {
    assert_error(errors(resource::expand, &format!("pub Post; {body}")), parts);
}

#[test]
fn unknown_names_have_suggestions() {
    resource_error(
        "attributes { attribute :title, :string, pubic?: true }",
        &["unknown option of attribute `pubic?`", "did you mean `public?`?", "`allow_nil?`"],
    );
    resource_error(
        "attributes { attribute :title, :string { alow_nil? false } }",
        &["did you mean `allow_nil?`?"],
    );
    resource_error(
        "attributes { atribute :title, :string }",
        &["unknown entry of `attributes` `atribute`", "did you mean `attribute`?"],
    );
    resource_error(
        "attributes { attribute :title, :string, lables: [en: \"Title\"] }",
        &["did you mean `labels`?"],
    );
    resource_error("atributes { }", &["unknown section `atributes`", "did you mean `attributes`?"]);
    resource_error(
        "actions { create :a { change set_atribute(:a, 1) } }",
        &["unknown change `set_atribute`", "did you mean `set_attribute`?"],
    );
    resource_error(
        "actions { create :a { validate presnt(:a) } }",
        &["unknown validation `presnt`", "did you mean `present`?"],
    );
    resource_error(
        "policies { policy acton_type(:read) { authorize_if always() } }",
        &["unknown check `acton_type`", "did you mean `action_type`?"],
    );
    resource_error(
        "relationships { belongs_to :a, A { authorize_read_with :erorr } }",
        &["unknown value `erorr`", "did you mean `error`?"],
    );
    assert_error(
        errors(resource::expand, "pub Post, domian: Blog; attributes { uuid_primary_key :id }"),
        &["unknown option of resource `domian`", "did you mean `domain`?"],
    );
    assert_error(
        errors(domain::expand, "pub Blog; resources { resorce Post }"),
        &["did you mean `resource`?"],
    );
}

#[test]
fn missing_and_wrong_values() {
    resource_error("attributes { attribute :title }", &["attribute :name, :type"]);
    resource_error("attributes { attribute title, :string, public?: 1 }", &["`true` or `false`"]);
    resource_error("relationships { has_many :posts }", &["expected `, Destination`"]);
    resource_error("aggregates { sum :total, :items }", &["a field is required"]);
    resource_error("calculations { calculate :a, :string }", &["a calculation is required"]);
    resource_error("calculations { calculate :a, :string, |a| b }", &["two arguments"]);
}

#[test]
fn values_of_the_wrong_kind() {
    let boolean = "expected `true` or `false`";
    let module = "expected identifier";
    for (body, expected) in [
        ("attributes { attribute 10, :string }", "expected a name such as `:name`"),
        ("attributes { attribute :foo, :string, primary_key?: 10 }", boolean),
        ("attributes { attribute :foo, :string, public?: \"an_invalid_value\" }", boolean),
        ("actions { create 10 }", "expected a name such as `:name`"),
        ("actions { create :create, primary?: 10 }", boolean),
        ("actions { read :read, primary?: 10 }", boolean),
        ("actions { update :update, primary?: 10 }", boolean),
        ("actions { destroy :destroy, primary?: 10 }", boolean),
        ("relationships { belongs_to :foobar, \"foobar\", public?: true }", module),
        ("relationships { belongs_to :foobar, Foobar, primary_key?: \"blah\" }", boolean),
        ("relationships { belongs_to :foobar, Foobar, public?: \"blah\" }", boolean),
        ("relationships { belongs_to :foobar, Foobar, define_attribute?: \"blah\" }", boolean),
        ("relationships { has_many :foobar, \"foobar\" { public? true } }", module),
        ("relationships { has_many :foobar, Foobar, public?: \"foo\" }", boolean),
        ("relationships { has_one :foobar, \"foobar\" { public? true } }", module),
        ("relationships { has_one :foobar, Foobar, public?: \"foo\" }", boolean),
        ("relationships { many_to_many :foobars, Foobar, through: \"some_table\" }", module),
        ("relationships { many_to_many :a, Foobar, through: A, public?: \"invalid\" }", boolean),
    ] {
        resource_error(body, &[expected]);
    }
}

#[test]
fn names_can_be_texts() {
    for body in [
        "actions { create \"default\" }",
        "relationships { belongs_to \"foobar\", Foobar, source_attribute: \"foo\" }",
        "relationships { has_many :foobar, Foobar { destination_attribute \"foo\" } }",
    ] {
        let expand = |body: &str| resource::expand.parse_str(&format!("Post; {body}")).unwrap();
        let with_atoms = as_atoms(body);
        assert_eq!(expand(body).to_string(), expand(&with_atoms).to_string());
    }
}
/// Writes every `"text"` as `:text`.
fn as_atoms(body: &str) -> String {
    let parts = body.split('"').enumerate();
    parts.map(|(i, part)| if i % 2 == 1 { format!(":{part}") } else { part.into() }).collect()
}

#[test]
fn builtin_usage() {
    resource_error(
        "actions { create :a { change set_attribute(:a) } }",
        &["wrong number of arguments, expected `set_attribute(:name, value, option: ..)`"],
    );
    resource_error(
        "policies { policy always { } }",
        &["`always` is called with parentheses: `always(..)`"],
    );
    resource_error(
        "policies { policy always() { authorize_if |a, b| true } }",
        &["matches(\"description\""],
    );
    resource_error("actions { create :a { change :foo } }", &["expected a change"]);
    resource_error("actions { create :a { change |a| a } }", &["two arguments", "changeset"]);
    resource_error("validations { validate expr(a > 1) }", &["`error_expr` is required"]);
}

#[test]
fn structs_with_fields() {
    let hint = "fields of a struct are written as `{Slugify, attribute: ..}`";
    resource_error("changes { change Slugify { attribute: :title } }", &[hint]);
    resource_error("changes { change {:slugify} }", &["expected `{MyStruct, field: value}`"]);
    let body = r#"changes {
        change {Slugify, attribute: :title, names: [:a, :b], text: "-", limit: 1 + 1, ..rest()}
        change {Slugify}, on: :create
        change {Slugify, []}, on: :create
        change {Slugify, [attribute: :title, limit: 1]}
        change Slugify { on :create }
        change {Slugify, on: :create} { on :create }
    }"#;
    assert_eq!(errors(crate::resource::expand, &format!("Post; {body}")), Vec::<String>::new());
}

#[test]
fn repeated_definitions() {
    resource_error(
        "attributes { attribute :a, :string { public? true public? false } }",
        &["`public?` is given more than once"],
    );
    resource_error("attributes { } attributes { }", &["`attributes` is given more than once"]);
    resource_error(
        "actions { read :list } code_interface { define :list, args: [:a] { args [:b] } }",
        &["`args` is given more than once"],
    );
    let header = "Post, domain: Blog, domain: Shop; attributes { }";
    assert_error(errors(resource::expand, header), &["`domain` is given more than once"]);
}

#[test]
fn several_errors_are_reported_and_the_rest_is_kept() {
    let input = "pub Post;
        attributes { attribute :a, :string, foo: 1  uuid_primary_key :id  attribut :b, :string }
        actions { read :all  create :c { acept [:a]  primary? true } }";
    entity::take_errors();
    let tokens = resource::expand.parse_str(input).unwrap();
    let mut messages = vec![];
    collect(tokens.clone(), &mut messages);
    assert_eq!(messages.len(), 3, "{messages:#?}");
    let text = tokens.to_string();
    for kept in ["struct Post", "uuid_primary_key", "\"all\"", "\"c\"", "primary = true"] {
        assert!(text.contains(kept), "expected `{kept}` in the expansion");
    }
}

#[test]
fn interfaces() {
    resource_error(
        "actions { read :list } code_interface { define :lst }",
        &["unknown action `lst`", "did you mean `list`?"],
    );
    assert_error(
        errors(domain::expand, "pub Blog; resources { resource Post { define :archive } }"),
        &["the type of the action `archive` is not known here", "type: :create"],
    );
    resource_error(
        "actions { read :list } code_interface { define :list, args: [:a, :a] }",
        &["the argument `a` is given more than once"],
    );
}

#[test]
fn expressions() {
    let error = |input| errors(expr::expand, input);
    assert_error(error("a = 1"), &["compare with `==`"]);
    assert_error(error("a % 2"), &["rem(a, b)"]);
    assert_error(error("a b"), &["unexpected token"]);
    assert_error(error("a +"), &["expected an expression after `+`"]);
    assert_error(error("a.b().c"), &["Use `[]` to access nested fields"]);
    assert_error(error("a == |x| x"), &["functions are only allowed"]);
    assert_error(error("actor(:id) == a"), &["`actor` must be pinned here, write `^actor(..)`"]);
    assert_error(error("^actor()"), &["expected `actor(:field)"]);
    assert_error(error("exists(1 + 1, true)"), &["expected `exists(path, expression)`"]);
    assert_error(error("if(a, do: 1, els: 2)"), &["unknown option `els`", "`else`"]);
    assert_error(
        error("case role { 1 }"),
        &["`case` expressions are not supported", "use `cond` instead"],
    );
    for text in [
        r##"fragment("#{^sneaky} ? > ?", 2, 1)"##,
        r#"fragment("? > ?" <> ^sneaky, 2, 1)"#,
        "fragment(^sneaky, 2, 1)",
    ] {
        assert_error(error(text), &["To prevent SQL injection attacks", "question marks"]);
    }
    assert_error(error(""), &["expected an expression"]);
}

#[test]
fn types() {
    assert_error(
        errors(types::new_type, "pub Email, constraints: []"),
        &["`subtype_of` is required"],
    );
    assert_error(
        errors(types::enum_type, "pub Status { :a, b: [lable: \"x\"] }"),
        &["unknown detail `lable`", "did you mean `label`?"],
    );
    assert_error(
        errors(types::typed_struct, "pub Money { feild :a, :string }"),
        &["did you mean `field`?"],
    );
}

#[track_caller]
fn reactor_error(body: &str, parts: &[&str]) {
    assert_error(errors(reactor::expand, &format!("pub Register; {body}")), parts);
}

#[test]
fn reactors_know_their_names() {
    reactor_error(
        "input :email  step :a { argument :x, input(:emial)  run f }",
        &["unknown input `emial`", "did you mean `email`?"],
    );
    reactor_error(
        "step :user, f  step :b, f { argument :x, result(:usr, [:id]) }",
        &["unknown step `usr`", "did you mean `user`?"],
    );
    reactor_error("step :user, f  step :b, f { wait_for [:user, :usr] }", &["unknown step `usr`"]);
    reactor_error("step :user, f  return :usr", &["did you mean `user`?"]);
    reactor_error("step :a, f  step :a, f", &["there are several steps named `a`"]);
    reactor_error("input :a  input :a", &["there are several inputs named `a`"]);
    reactor_error(
        "step :a, f { argument :x, value(1)  argument :x, value(2) }",
        &["there are several arguments named `x`"],
    );
    reactor_error(
        "step :a, f { wait_for :c }  step :b, f { wait_for :a }  step :c, f { wait_for :b }",
        &["the steps `a`, `c`, `b` wait for each other"],
    );
    reactor_error("step :a, f { wait_for :a }", &["the step `a` waits for itself"]);
}

#[test]
fn nested_steps_have_their_own_scope() {
    // Steps inside see the ones outside, but not the other way around
    let body = "step :before, f
        map :items {
            source result(:before)
            step :a, f { argument :x, element(:items)  argument :y, result(:before) }
            group :b { step :c, f { argument :a, result(:a)  argument :x, element(:items) } }
            return :b
        }";
    assert_eq!(errors(reactor::expand, &format!("Register; {body}")), Vec::<String>::new());
    reactor_error(&format!("{body} step :d, f {{ wait_for :a }}"), &["unknown step `a`"]);
    reactor_error(
        "group :g { step :a, f { wait_for :b } }  step :b, f { wait_for :g }",
        &["the steps `g`, `b` wait for each other"],
    );
    reactor_error(
        "switch :s { on value(1)  matches? p { step :a, f }  default { step :b, f { wait_for :a } } }",
        &["unknown step `a`"],
    );
    reactor_error(
        "step :a, f { argument :x, element(:items) }",
        &["`element(:items)` is only available inside of a map step"],
    );
    reactor_error(
        "map :items { source value([1])  step :a, f { argument :x, element(:itms) } }",
        &["unknown map step `itms`", "did you mean `items`?"],
    );
    // The arguments of a group are inputs of the steps inside, and the ones of a map are arguments
    let body = "input :a
        group :g { step :b, f { argument :x, input(:b) }  argument :b, input(:a) }
        map :m {
            source value([1])
            argument :b, input(:a)
            template :t { template \"{b}\" }
        }";
    assert_eq!(errors(reactor::expand, &format!("Register; {body}")), Vec::<String>::new());
    reactor_error(
        "input :a  group :g { argument :b, input(:a)  step :c, f { argument :x, input(:c) } }",
        &["unknown input `c`", "did you mean"],
    );
    reactor_error(
        "input :a  group :g { argument :b, input(:b)  step :c, f }",
        &["unknown input `b`"],
    );
    reactor_error(
        "transaction :t, Post { step :a, f  return :b }",
        &["unknown step `b`", "did you mean `a`?"],
    );
}

#[test]
fn reactor_steps_are_checked() {
    reactor_error("stp :a, f", &["unknown entry of `reactor` `stp`", "did you mean `step`?"]);
    reactor_error("step :a", &["Step has no implementation"]);
    reactor_error("step :a, A { run f }", &["both an implementation module and a run function"]);
    reactor_error("step :a, A { undo f }", &["both an implementation module and a undo function"]);
    reactor_error("step :a, A { backoff f }", &["an implementation module and a backoff function"]);
    reactor_error("step :a { run |a, b, c| a }", &["at most 2 arguments"]);
    reactor_error("step :a, f { max_retries :never }", &["expected a number or `:infinity`"]);
    reactor_error("step :a, f { argument :x, inputs(:y) }", &["did you mean `input`?"]);
    reactor_error("step :a, f { argument :x, :y }", &["expected `input(:name)`, `result(:step)`"]);
    reactor_error("update :a, Post", &["`initial` is required"]);
    reactor_error("get :a, Post", &["`by` is required"]);
    reactor_error("get :a, Post { by %{} }", &["At least one lookup field must be specified"]);
    reactor_error("create :a, Post { inputs %{} }", &["expected at least one input"]);
    reactor_error(
        "create :a, Post { inputs %{a: value(1)}  inputs %{a: value(2)} }",
        &["there are multiple inputs for `a`"],
    );
    reactor_error("create :a, Post { undo :always }", &["`undo_action` is required"]);
    reactor_error("create :a, Post { undo :alwys }", &["did you mean `always`?"]);
    reactor_error("create :a, Post { upsrt? true }", &["did you mean `upsert?`?"]);
    reactor_error("change :a, set_attribute(:a, 1)", &["`initial` is required"]);
    reactor_error("map :a { step :b, f }", &["`source` is required"]);
    reactor_error("switch :a { default { step :b, f } }", &["`on` is required"]);
    reactor_error("around :a, |run| run() { step :b, f }", &["three arguments"]);
    reactor_error("recurse :a, Other", &["`max_iterations` or `exit_condition` is required"]);
    reactor_error("template :a { argument :x, value(1) }", &["`template` is required"]);
    reactor_error(
        "template :a { argument :name, value(1)  template \"{{x}} {nme.first}\" }",
        &["unknown argument `nme`", "did you mean `name`?"],
    );
    resource_error(
        "actions { action :a { run reactor(A, asinc?: true) } }",
        &["did you mean `async?`"],
    );
}

#[test]
fn several_errors_of_a_reactor_are_reported() {
    let input = "Register; input :a  step :a, f { rn f }  step :b, f { wait_for :a }  stp :c, f";
    let messages = errors(reactor::expand, input);
    assert_eq!(messages.len(), 2, "{messages:#?}");
}

#[test]
fn names_of_fields_are_in_known_languages() {
    let error = |labels: &str, part: &str| {
        let body = format!("attributes {{ attribute :price, :decimal, labels: {labels} }}");
        resource_error(&body, &[part]);
    };
    error("[korean: \"가격\"]", "`korean` is not a language");
    error("[ko: \"가격\", ko: \"값\"]", "there are two names for `ko`");
    error("[zh_TW: \"售價\", \"zh-TW\": \"價格\"]", "there are two names for `zh-TW`");
    error("[ko: \" \"]", "the name is empty");
    error("[ko: 1]", "expected names by language");
    error("[\"가격\"]", "expected names by language");
}
