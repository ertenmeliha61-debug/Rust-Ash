//! The examples of `Ash.Scope`

use super::*;
use crate::support::{see, seen};
use ash::Scope;

#[derive(Clone, Debug)]
struct MyScope {
    current_user: Record,
    current_tenant: &'static str,
    locale: &'static str,
}
impl Scope for MyScope {
    fn actor(&self) -> Option<Value> {
        Some((&self.current_user).into())
    }
    fn tenant(&self) -> Option<Value> {
        Some(self.current_tenant.into())
    }
    fn context(&self) -> Option<Map> {
        Some(map! { shared: map! { locale: self.locale } })
    }
}

domain! {
    pub Blog;
    resources {
        resource Post { define :create_post, action: :create, args: [:title] }
        resource Note { define :create_note, action: :create, args: [:text] }
        resource User
    }
}
resource! {
    pub User, domain: Blog, data_layer: Ets;
    ets { private? true }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :name, :string, public?: true }
}
fn describe(who: &str, context: &Context) -> String {
    let locale = context.source_context.get_atom("shared").map(|shared| shared.field("locale"));
    let actor = context.actor().field("name");
    format!("{who}: {actor} {} {}", context.tenant.clone().unwrap(), locale.unwrap_or_default())
}
resource! {
    pub Post, domain: Blog, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :context }
    actions {
        default_accept :*
        defaults [:read, create: :*]
        update :rename {
            accept [:title]
            require_atomic? false
            change |changeset, context| { see(describe("rename", context)); changeset }
        }
    }
    attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
    changes {
        change |changeset, context| {
            see(describe("post", context));
            // The context is the scope of what is called from here.
            let context = context.clone();
            changeset.after_action(move |_, post| {
                Blog::create_note(post.value("title"), (), opts! { scope: context.clone() })?;
                // If not using it as a scope, the alternative is this
                Blog::create_note("again", (), Opts::from(&context))?;
                Ok(post)
            })
        }, on: [:create]
    }
}
resource! {
    pub Note, domain: Blog, data_layer: Ets;
    ets { private? true }
    multitenancy { strategy :context }
    actions { default_accept :*  defaults [:read, create: :*] }
    attributes { uuid_primary_key :id  attribute :text, :string, public?: true }
    changes { change |changeset, context| { see(describe("note", context)); changeset } }
}

fn scope() -> MyScope {
    let user = create(User, map! { name: "ted" });
    MyScope { current_user: user, current_tenant: "org_1", locale: "en" }
}

#[test]
fn everything_at_once() {
    seen();
    let post = Blog::create_post("new post", (), opts! { scope: scope() }).unwrap();
    assert_eq!(seen(), ["post: ted org_1 en", "note: ted org_1 en", "note: ted org_1 en"]);
    let changeset =
        Changeset::for_create(Post, "create", map! { title: "x" }, opts! { scope: scope() });
    ash::create(changeset, ()).unwrap();
    seen();
    let changeset =
        Changeset::for_update(&post, "rename", map! { title: "y" }, opts! { scope: scope() });
    ash::update(changeset, ()).unwrap();
    assert_eq!(seen(), ["rename: ted org_1 en"]);
    assert_eq!(ash::count(Note, opts! { scope: scope() }).unwrap(), 4);
}

#[test]
fn given_options_replace_the_ones_of_the_scope() {
    seen();
    let other = create(User, map! { name: "other" });
    let opts = opts! {
        scope: scope(), actor: other, tenant: "org_2",
        context: map! { shared: map! { more: true } }
    };
    Blog::create_post("x", (), opts).unwrap();
    // The context is merged.
    assert_eq!(seen()[0], "post: other org_2 en");
    let opts = Opts::from_scope(scope());
    assert_eq!((opts.tenant, opts.authorize), (Some("org_1".into()), None));
}

#[test]
fn maps() {
    let opts = |scope: Map| Opts::from_scope(scope);
    let nobody = opts(map! { actor: Value::Nil, tenant: "org_42" });
    assert_eq!((nobody.actor, nobody.tenant), (Some(Value::Nil), Some("org_42".into())));
    let given = opts! { scope: map! { tenant: "org_42" }, tenant: "org_73", action: "publish" };
    let given = given.apply_scope();
    assert_eq!((given.tenant, given.action), (Some("org_73".into()), Some(atom!("publish"))));
}
