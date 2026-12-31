//! The procedural macros of the `ash` crate: `resource!`, `domain!`, `expr!` and friends. Use them
//! through `ash`, which re-exports them; the syntax is described in `docs/dsl.md`.

mod builtins;
mod callbacks;
mod convert;
mod domain;
mod entity;
mod expr;
mod extension;
mod interface;
mod location;
mod policy;
mod pub_sub;
mod reactor;
mod resource;
mod term;
#[cfg(test)]
mod tests;
mod types;
mod util;

use proc_macro::TokenStream;
use syn::Error;
use syn::parse::{ParseStream, Parser};

fn run(
    parser: impl FnOnce(ParseStream) -> syn::Result<proc_macro2::TokenStream>,
    input: TokenStream,
) -> Result<TokenStream, Error> {
    parser.parse(input).map(Into::into)
}

/// Builds an expression (`ash::Expr`).
///
/// ```
/// use ash::prelude::*;
///
/// expr!(title == "x" and (score > 1 or not is_nil(author_id)));
/// // `^` inserts values from outside
/// let limit = 10;
/// assert_eq!(format!("{:?}", expr!(score > ^limit or is_nil(score))), "score > 10 or is_nil(score)");
/// // and templates, which are filled in when an action runs
/// expr!(author.id == ^actor(:id) and exists(comments, body == ^arg(:body)));
/// ```
#[proc_macro]
pub fn expr(input: TokenStream) -> TokenStream {
    run(expr::expand, input).unwrap_or_else(|error| {
        let error = error.to_compile_error();
        // Keeps the type of the expression known, so that there is one error and not several
        quote::quote! {{ #error ::ash::Expr::Value(::ash::Value::Nil) }}.into()
    })
}

/// Like [`run`], for macros that define items: the error becomes an item.
fn define(
    parser: impl FnOnce(ParseStream) -> syn::Result<proc_macro2::TokenStream>,
    input: TokenStream,
) -> TokenStream {
    // Left over when the last expansion did not finish
    entity::take_errors();
    run(parser, input).unwrap_or_else(|error| {
        let errors = entity::take_errors();
        let error = if errors.is_empty() { error.to_compile_error() } else { errors };
        error.into()
    })
}

/// Defines a resource. See `docs/dsl.md` for the syntax.
///
/// ```
/// use ash::prelude::*;
///
/// resource! {
///     pub Post, domain: Blog, data_layer: Ets;
///
///     attributes {
///         uuid_primary_key :id
///         attribute :title, :string, allow_nil?: false, public?: true
///     }
///     actions { defaults [:read, :destroy, create: :*, update: :*] }
/// }
/// # domain! { pub Blog; resources { resource Post } }
///
/// # fn main() -> ash::Result<()> {
/// let post = ash::create_input(Post, map! { title: "Hello" }, ())?;
/// assert_eq!(post["title"], "Hello".into());
/// # Ok(())
/// # }
/// ```
#[proc_macro]
pub fn resource(input: TokenStream) -> TokenStream {
    define(resource::expand, input)
}

/// Defines a domain.
///
/// ```
/// use ash::prelude::*;
///
/// domain! {
///     pub Blog;
///     resources {
///         resource Post {
///             define :create_post, action: :create, args: [:title]
///             define :list_posts, action: :read
///         }
///     }
/// }
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :title, :string, public?: true }
/// #     actions { defaults [:read, create: :*] }
/// # }
///
/// # fn main() -> ash::Result<()> {
/// Blog::create_post("Hello", (), ())?;
/// assert_eq!(Blog::list_posts((), ())?.len(), 1);
/// # Ok(())
/// # }
/// ```
#[proc_macro]
pub fn domain(input: TokenStream) -> TokenStream {
    define(domain::expand, input)
}

/// Defines a part of a resource, to split large definitions. The sections are the same as the ones of
/// [`resource!`]. Name the resource with `of` when the fragment has a `code_interface`.
///
/// ```
/// use ash::prelude::*;
///
/// resource_fragment! {
///     pub PostPolicies, of: Post;
///     policies { policy action_type(:read) { authorize_if actor_present() } }
/// }
/// resource! {
///     pub Post, fragments: [PostPolicies], domain: Blog, authorizers: [PolicyAuthorizer];
///     // ..
/// #   attributes { uuid_primary_key :id }
/// #   actions { defaults [:read] }
/// }
/// # domain! { pub Blog; resources { resource Post } }
///
/// # fn main() -> ash::Result<()> {
/// assert!(!ash::can((Post, "read"), Value::Nil, ())?);
/// # Ok(())
/// # }
/// ```
#[proc_macro]
pub fn resource_fragment(input: TokenStream) -> TokenStream {
    define(resource::fragment, input)
}

/// Defines a part of a domain, like [`resource_fragment!`].
#[proc_macro]
pub fn domain_fragment(input: TokenStream) -> TokenStream {
    define(domain::fragment, input)
}

/// Defines an enum type.
///
/// ```
/// use ash::prelude::*;
/// use ash::types::{AsType, cast_input};
///
/// enum_type! { pub Status { :draft, published: "Visible to everyone" } }
///
/// let status = cast_input(&Status::type_ref(), "published".into(), &kw! {});
/// assert_eq!(status, Ok(atom!("published").into()));
/// assert!(cast_input(&Status::type_ref(), "deleted".into(), &kw! {}).is_err());
/// ```
#[proc_macro]
pub fn enum_type(input: TokenStream) -> TokenStream {
    define(types::enum_type, input)
}

/// Defines a type with constraints baked in.
///
/// ```
/// use ash::prelude::*;
///
/// new_type! { pub Email, subtype_of: :string, constraints: [match: r"@"] }
/// resource! {
///     pub User, domain: Accounts, data_layer: Ets;
///     attributes { uuid_primary_key :id  attribute :email, Email, public?: true }
///     actions { defaults [create: :*] }
/// }
/// # domain! { pub Accounts; resources { resource User } }
///
/// # fn main() {
/// assert!(ash::create_input(User, map! { email: "ada@example.com" }, ()).is_ok());
/// assert!(ash::create_input(User, map! { email: "ada" }, ()).is_err());
/// # }
/// ```
#[proc_macro]
pub fn new_type(input: TokenStream) -> TokenStream {
    define(types::new_type, input)
}

/// Defines a struct with typed fields.
///
/// ```
/// use ash::prelude::*;
///
/// typed_struct! {
///     pub Money {
///         field :amount, :integer, allow_nil?: false
///         field :currency, :string, default: "EUR"
///     }
/// }
///
/// # fn main() -> ash::Result<()> {
/// let money = Money::new(map! { amount: "10" })?;
/// assert_eq!((&money["amount"], &money["currency"]), (&10.into(), &"EUR".into()));
/// assert!(Money::new(map! { currency: "USD" }).is_err());
/// # Ok(())
/// # }
/// ```
#[proc_macro]
pub fn typed_struct(input: TokenStream) -> TokenStream {
    define(types::typed_struct, input)
}

/// Defines a module of signals.
///
/// ```
/// use ash::prelude::*;
/// use ash::signals::testing::assert_emits;
///
/// signals! {
///     pub BlogSignals { signal :post_created { argument :id, :uuid, allow_nil?: false } }
/// }
/// resource! {
///     pub Post, domain: Blog, data_layer: Ets;
///     signals_out { emit :create, BlogSignals, :post_created, fields: [:id] }
///     // ..
/// #   attributes { uuid_primary_key :id }
/// #   actions { defaults [:create] }
/// }
/// # domain! { pub Blog; resources { resource Post } }
///
/// # fn main() {
/// let (post, signal) = assert_emits(BlogSignals, "post_created", map! {}, || {
///     ash::create_input(Post, (), ()).unwrap()
/// });
/// assert_eq!(signal["id"], post["id"]);
/// # }
/// ```
#[proc_macro]
pub fn signals(input: TokenStream) -> TokenStream {
    define(types::signals, input)
}

/// Defines a reactor: steps that depend on each other, and are undone when one of them fails.
///
/// ```
/// use ash::prelude::*;
///
/// reactor! {
///     pub Register;
///     input :email
///     create :user, User, :register { inputs %{email: input(:email)} }
///     create :profile, Profile { inputs %{user_id: result(:user, [:id])} }
///     return :user
/// }
/// # resource! {
/// #     pub User, domain: Accounts, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :email, :string, public?: true }
/// #     actions { create :register { accept [:email] } }
/// # }
/// # resource! {
/// #     pub Profile, domain: Accounts, data_layer: Ets;
/// #     attributes { uuid_primary_key :id  attribute :user_id, :uuid, public?: true }
/// #     actions { defaults [:read, create: :*] }
/// # }
/// # domain! { pub Accounts; resources { resource User  resource Profile } }
///
/// # fn main() -> ash::Result<()> {
/// let user = Register::run(map! { email: "ada@example.com" }, ())?;
/// assert_eq!(user.field("email"), "ada@example.com".into());
/// assert_eq!(ash::count(Profile, ())?, 1);
/// # Ok(())
/// # }
/// ```
#[proc_macro]
pub fn reactor(input: TokenStream) -> TokenStream {
    define(reactor::expand, input)
}

/// Builds a `LoadStatement`.
///
/// ```
/// use ash::prelude::*;
///
/// let suffix = "?";
/// let load = load![author, comments: [author: [name]], shout: { suffix: suffix }];
/// Query::new(Post).load(load);
/// # resource! {
/// #     pub Post, domain: Blog, data_layer: Ets;
/// #     attributes { uuid_primary_key :id }
/// #     actions { defaults [:read] }
/// # }
/// # domain! { pub Blog; resources { resource Post } }
/// ```
#[proc_macro]
pub fn load(input: TokenStream) -> TokenStream {
    run(types::load, input).unwrap_or_else(|error| {
        let error = error.to_compile_error();
        quote::quote! {{ #error ::ash::LoadStatement::new() }}.into()
    })
}

/// Tells Ash which optional methods an implementation of `Change`, `Validation`, `Calculation`,
/// `ManualCreate`, `ManualUpdate`, `ManualDestroy` or `Type` defines.
///
/// Ash has to know, for example, whether a change can be atomic before it calls it. Rust can not
/// find out whether a method was overridden, so the traits have methods that say it, such as
/// `is_atomic` and `has_batch_change`. This writes them, unless they are there already.
///
/// ```
/// use ash::prelude::*;
/// use ash::resource::change::{AtomicChange, Change};
/// use ash::types::Atomic;
///
/// struct Bump;
/// #[callbacks]
/// impl Change for Bump {
///     fn change(&self, changeset: Changeset, _context: &Context) -> Changeset {
///         let score = changeset.get_attribute("score").as_int().unwrap_or(0);
///         changeset.change_attribute("score", score + 1)
///     }
///     // Without `#[callbacks]`, this is only used with an `is_atomic` that returns true
///     fn atomic(&self, _: &Changeset, _: &Context) -> ash::Result<Atomic<AtomicChange>> {
///         Ok(Atomic::Atomic(AtomicChange::set("score", expr!(score + 1))))
///     }
/// }
/// assert!(Bump.is_atomic() && Bump.has_change() && !Bump.has_batch_change());
/// ```
#[proc_macro_attribute]
pub fn callbacks(attribute: TokenStream, item: TokenStream) -> TokenStream {
    let original = item.clone();
    match callbacks::expand(attribute.into(), item.into()) {
        Ok(item) => item.into(),
        Err(error) => {
            // The implementation stays, so that this is the only error
            let mut out: TokenStream = error.to_compile_error().into();
            out.extend(original);
            out
        }
    }
}
