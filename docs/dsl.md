# The DSL

The macros accept a syntax that stays as close to the Elixir DSL as Rust tokens allow. The rules:

* `do ... end` becomes `{ ... }`.
* Options keep their names, including the question mark: `allow_nil? false`.
* Atoms are written `:name` (or `:"any text"`), and `:*` is the wildcard.
* Entities and options are separated by nothing but whitespace; `,` and `;` are also allowed.
* Options can be written inline after the arguments, `attribute :title, :string, public?: true`, or in
  a block, or both.
* Literals are Elixir's: `:atom`, `"string"`, `1`, `1.5`, `true`, `nil`, `[1, 2]`, `[key: 1]`,
  `%{key: 1, "key" => 2}`, `{:a, :b}`. Anything else is a Rust expression: paths, calls, closures,
  or anything in parentheses.
* `~r/../` is written as a string: `match: r"^\d+$"`. `&Mod.fun/0` is written as a path or closure:
  `default Value::now`, `default || 1 + 1`.
* Resources, domains, types, changes and so on are referred to by their Rust path, and
  `{MyChange, option: value}` is a struct with fields.

```rust
use ash::prelude::*;

resource! {
    /// A blog post.
    pub Post, domain: Blog, data_layer: Ets, authorizers: [PolicyAuthorizer], notifiers: [PubSub];
    // Other header options: name: "MyApp.Blog.Post", extensions: [..], simple_notifiers: [..],
    // embedded: true (or data_layer: :embedded), embed_nil_values?: false, fragments: [..],
    // validate_domain_inclusion?: false, primary_read_warning?: false.
    // The default name is `module::path::Post`.

    resource {
        description "A blog post"
        base_filter expr(is_nil(archived_at))
        plural_name :posts
    }

    ets { private? true }                       // sections of the data layer and of extensions

    attributes {
        uuid_primary_key :id
        attribute :title, :string { allow_nil? false  public? true  constraints [max_length: 100] }
        attribute :price, :decimal, public?: true, labels: [ko: "가격", en: "Price", zh_TW: "價格"]
        attribute :status, Status, default: :draft, public?: true
        attribute :tags, {:array, :string}, default: []
        attribute :score, :integer { default 0 }
        create_timestamp :inserted_at
        update_timestamp :updated_at
        // or both of them: timestamps()
    }

    relationships {
        belongs_to :author, Author { allow_nil? false  public? true }
        has_many :comments, Comment { filter expr(hidden == false)  sort [inserted_at: :desc] }
        many_to_many :categories, Category {
            through PostCategory
            source_attribute_on_join_resource :post_id
            destination_attribute_on_join_resource :category_id
        }
        has_many :likes, Like { manual MyManualRelationship }
    }

    calculations {
        calculate :title_length, :integer, expr(string_length(title))
        calculate :shout, :string, Shout { argument :suffix, :string, default: "!" }
        calculate :inline, :string, |records, context| { Ok(vec![Value::Nil; records.len()]) }
    }

    aggregates {
        count :comment_count, :comments { filter expr(hidden == false) }
        first :latest_comment, :comments, :body { sort inserted_at: :desc }
        exists :has_comments, :comments
        custom :names, [:comments, :author], :string { implementation MyAggregate  field :name }
    }

    identities {
        identity :unique_title, [:title, :author_id], pre_check_with: Blog
    }

    actions {
        defaults [:read, :destroy, create: :*, update: [:title]]
        default_accept [:title]

        create :publish {
            accept [:title]
            argument :notify, :boolean { default false }
            validate present(:title)
            validate compare(:score, greater_than: 0) { where [changing(:score)]  message "no" }
            change set_attribute(:status, :published)
            change |changeset, context| changeset.force_change_attribute("score", 1)
            change after_action(|changeset, record, context| Ok(record))
            change manage_relationship(:comments, type: :direct_control)
            upsert? true
            upsert_identity :unique_title
        }
        read :search {
            argument :text, :string, allow_nil?: false
            filter expr(contains(title, ^arg(:text)))
            prepare build(sort: [title: :asc], load: [:author])
            prepare |query, context| query.limit(10)
            pagination offset?: true, default_limit: 20, countable: true
        }
        update :archive {
            accept []
            require_atomic? false
            change atomic_update(:score, expr(score + 1))
        }
        destroy :soft { soft? true  change set_attribute(:archived_at, Value::now) }
        action :ping, :string {
            argument :name, :string
            run |input, context| Ok(format!("pong {}", input.get_argument("name")))
        }
        action :register, :struct {                       // see "Reactors"
            argument :email, :string
            run reactor(Register)
        }
    }

    changes { change MyChange { on [:create, :destroy] } }
    preparations { prepare MyPreparation }
    validations { validate match(:title, r"^\w") }
    pipelines { pipeline :audit { change MyChange } }      // used with `pipe_through [:audit]`

    policies {
        default_access_type :filter
        bypass actor_attribute_equals(:admin, true) { authorize_if always() }
        policy action_type(:read) { authorize_if expr(author_id == ^actor(:id)) }
        policy [action_type(:update), changing_attributes([:title])] {
            description "Only authors"
            forbid_unless relates_to_actor_via(:author)
            authorize_if always()
        }
        policy_group action_type(:destroy) { policy always() { authorize_if never() } }
    }
    field_policies {
        private_fields :include
        field_policy :score { authorize_if actor_present() }
        field_policy :* { authorize_if always() }
    }

    code_interface {
        define :publish, args: [:title]
        define :get_post, action: :read, get_by: [:id]
        define_calculation :title_length, args: [{:ref, :title}]
    }

    multitenancy { strategy :attribute  attribute :org_id  global? true }
    temporal { attribute :valid_at }
    pub_sub {
        module MyBroker
        prefix "post"
        publish :publish, ["published", :id]
        publish_all :update, [[:id, nil], "updated"]
    }
    signals_in { from BlogSignals { on :post_created, :handle, delivery: Inline } }
    signals_out { emit :publish, BlogSignals, :post_created, fields: [:id] }
}

domain! {
    pub Blog;

    domain { description "The blog" }             // and `short_name`
    execution { timeout 30_000 }
    authorization { authorize :by_default  require_actor? false }
    resources {
        resource Author
        resource Post {
            define :list_posts, action: :read
            // The macro can not see the actions of the resource, so unless the action is called
            // create, read, update or destroy, or `get_by` is given, say what type it has.
            define :archive_post, action: :archive, type: :update
        }
    }
}
```

`resource!` defines a unit struct that implements `ResourceModule`, and, for embedded resources,
`AsType`. `Post::resource()` is the definition. Code interfaces become associated functions of the
struct (of the domain struct for `domain!`):

```rust
// args in order, then params, then opts. `()` means no params and default options.
Post::publish("Title", map! { notify: true }, opts! { actor: user })?;   // -> Record
Post::get_post(id, (), ())?;                                             // -> Record
Blog::list_posts((), ())?;                                               // -> Results
Blog::archive_post(&post, (), ())?;                                      // -> Record
Post::can_publish(&user, "Title", (), ())?;                              // -> bool
Post::changeset_to_publish("Title", (), ());                             // -> Changeset
```

There are no `!` variants: use `?` or `unwrap`. Optional args (`{:optional, :name}`) take an
`Option<Value>`. `get?`/`get_by` functions with `not_found_error?: false` return `Option<Record>`, and
destroy functions always do, since the record is only returned with `return_destroyed`. Updates and
destroys with `require_reference?: false` run on everything that the `query` option matches, and return a
`BulkResult`. Generic actions and calculations (`define_calculation`, called with args and then opts)
return a `Value`.

More functions, next to `publish`, `can_publish` and `changeset_to_publish`:

* `query_to_list_posts` for read actions, `input_to_ping` for generic actions.
* `publish_many(args, [params, ..], opts)`, `archive_post_many(records_or_ids_or_query, args, params,
  opts)`: bulk actions, returning a `BulkResult`. `Post` itself is the query for all records.
* `list_posts_stream((), ())` reads in batches.

The macro has to know the type of the action. `resource!` sees its own actions; elsewhere (`domain!`,
fragments) add `type: :update` unless the name says it, as shown above. With `get_by_identity` in a
domain, the identity is a single parameter: the value, or a map when it has several keys. `namespace
:admin` (or `namespace Admin`), for the whole section or as an option of `define`, puts the functions on
`PostAdmin` (or `BlogAdmin`), a struct that the macro defines.

## Notes on `resource!` and `domain!`

* A doc comment in front of the name, or of any entity with a `description`, is its description.
* `labels` are the [names](#names-for-people) of a field or an action for people.
* `filter` takes an expression or a keyword list: `filter [hidden: false, score: [greater_than: 1]]`,
  also with `is_nil: :name`, `or: [[..], [..]]`, `not: [..]` and `author: [name: "x"]`.
* `sort` takes `:name`, `"-name,title"`, `[title: :asc, "author.name": :desc_nils_last]`, calculations with
  arguments `[full_name: {%{separator: " "}, :asc}]`, and expressions `[{calc(a + b, type: :integer), :desc}]`.
* `load` takes `:name`, `[:a, b: [:c]]`, and arguments: `[full_name: %{separator: " "}]`, or together
  with nested loads `[full_name: {%{separator: " "}, [:x]}]`.
* `validate expr(..)` needs an `error_expr: expr(error(InvalidAttribute, %{field: :a}))`.
* Checks can be of any kind: `authorize_if MyCheck` works for a `Check`, `SimpleCheck` and `FilterCheck`.
  Checks with options are Rust expressions in parentheses, `authorize_if (HasRole { role: "admin" })`, or calls
  of a function that returns a `CheckRef`. `authorize_if MyCheck, name: ".."` says what breakdowns call it.
* Resources and types that are defined inside of functions need a `name:` when there are several with
  the same name in a module, since the default name does not contain the function.
* Lists of names, as in `accept` or `select`, can contain constants, and constants can hold several
  names: `accept [SHARED, :score]` with `const SHARED: [&str; 2] = ["title", "body"];`.
* A generic action has to return what `returns` and `constraints` say, also the `fields` of a map. Everything else is an error, and
  nothing that the action did in a transaction stays. Values are not cast.
* An `error_handler` returns the error to use, several of them, or `None` to ignore the error.
* Interfaces of generic actions and calculations return a `bool` when their name ends in `?`: `define
  :user_exists?` is `Accounts::user_exists(email, (), ())? -> bool`.
* `defaults []` keeps embedded resources from getting all default actions.
* In constraints, `type: Status`, `inner_type: Status` and `{:array, Status}` are types, and
  `instance_of: Post` is a resource.
* Sections with other names belong to the data layer or to [extensions](extensions.md), and end up in
  `ResourceDsl::sections`: `name value` is an option, `name { .. }` a nested section, and anything with
  more arguments or options, or that is there several times, is an entity.
* `Post::dsl()` is the definition as written, `Post::NAME` its name.
* All errors in a definition are reported at once, and the rest of it still exists.

Split large definitions into fragments. `of` is only needed for code interfaces:

```rust
resource! { pub Post, fragments: [PostPolicies]; attributes { .. } }
resource_fragment! { pub PostPolicies, of: Post; policies { .. }  code_interface { .. } }
domain_fragment! { pub BlogPosts, of: Blog; resources { .. } }      // domain! { pub Blog, fragments: [BlogPosts]; }
```

## Names for people

`labels` says what people call an action or a field, in as many languages as you like:

```rust
update :restock {
    labels [ko: "재고 입고", ja: "在庫を補充", en: "Restock", zh_TW: "補貨入庫", zh_CN: "补货入库"]
    argument :quantity, :integer, allow_nil?: false
}
attribute :price, :decimal, public?: true,
    labels: [ko: "판매 가격", ja: "販売価格", en: "Price", zh_TW: "售價", zh_CN: "售价"]
```

* Actions, attributes, arguments, relationships, calculations, aggregates and the fields of `typed_struct!` have the option,
  and so do the `fields` of a map in `constraints`. A resource has it in `resource { .. }`, and a domain in `domain { .. }`.
* The attribute of a `belongs_to` is called like the relationship, with an "ID" behind it: `고객` makes `고객 ID`.
* Without labels, clients and the studio still get those of the fields `id`, `inserted_at`, `created_at` and `updated_at`, and
  of the actions `create`, `read`, `update`, `destroy` and `delete`, in Korean, Japanese, English, Traditional and Simplified
  Chinese. What you write yourself always wins.
* An input that is an attribute has the names of the attribute.
* They change nothing about what anything does, and are an addition to what Ash for Elixir has. In Rust, they are
  `attribute.labels.get("ko")`. Clients get them as `x-labels` in the [OpenAPI document](rest.md#the-document), and the
  [studio](studio.md#fields) shows them and writes them into types for clients.

## Reactors

`reactor!` is the counterpart of `use Ash.Reactor`. The steps run as soon as everything they refer to
is available, at the same time when possible, and otherwise in the order in which they are written. When
one of them fails, the ones before it are undone, the last one first.

```rust
reactor! {
    /// Signs somebody up.
    pub Register;                                       // or `pub Register, name: "Register";`

    ash { default_domain Accounts }                     // for steps whose resource has no domain
    input :email { transform |email| email.to_string().to_lowercase() }
    input :plan, default: "free"

    create :user, User, :register {
        inputs %{email: input(:email)}
        undo :outside_transaction                       // or :always. The default is :never
        undo_action :unregister
    }
    read_one :plan, Plan { inputs %{name: input(:plan)}  fail_on_not_found? true }
    step :charge {
        argument :price, result(:plan, [:price])
        argument :user, result(:user) { transform |user| user.field("id") }
        run |arguments, context| payments::charge(&arguments["user"], &arguments["price"])
        compensate |error, arguments, context| Ok(Compensation::retry())
        undo |payment, arguments, context| payments::refund(payment)
        max_retries 3
        async? false
    }
    create :subscription, Subscription {
        inputs %{user_id: result(:user, [:id]), plan_id: result(:plan, [:id])}
        actor result(:user)
        wait_for :charge
        where |arguments| arguments["input"].field("plan_id").is_truthy()
    }
    return :user                                        // the default is the last step
}

Register::run(map! { email: "ada@example.com" }, opts! { actor: admin })?;      // -> Value
```

`reactor!` defines a unit struct that implements `ReactorModule`. `run_with(inputs, opts,
&Options)` has options for the engine, and `start(inputs, opts)` gives an `Execution` that can be
resumed when a step halts (`run` is an error then), and undone when it is complete. The definition is checked against the
resources on first use; `Register::try_reactor()` returns the errors, for example in a test. Names of
inputs, steps and options are checked by the compiler.

In a generic action, `run reactor(Register)` or `run Register` takes the arguments as inputs, so there
has to be one for every input without a default. `reactor(Register, async?: false, max_concurrency: 4,
timeout: 5_000, max_iterations: 100, halt_timeout: 5_000, undo_timeout: 5_000)` has options. With `transaction? true` the steps run in the thread of the transaction.

Values come from templates: `input(:name)`, `result(:step)`, `element(:map)` (the current item, inside
of a `map`), `value(..)` with any literal, each with an optional path (`result(:user, [:address, 0])`
or `result(:user, :id)`), or a Rust expression of type `Template` or `Source` in parentheses. A step
fails when there is nothing at the path.

All steps have `description`, `async?`, `wait_for :step` (or a list), `where |arguments, context| bool`
and `guard |arguments, context| Guard`, except for `change`, which has other conditions. The last one is
asked first. Closures may
leave out trailing parameters, and return `ash::Result`, except where noted.

| Step | Contents |
| --- | --- |
| `create`, `read`, `read_one`, `get`, `update`, `destroy`, `action` `:name, Resource, :action` | `inputs` (several times, `{ transform \|inputs\| .. }`), `actor`, `tenant`, `context`, `load`, `domain`, `authorize?`, `undo`, `undo_action`; `initial` (for `create` a changeset or resource), `upsert?`, `upsert_identity`, `by`, `fail_on_not_found?`, `return_destroyed?` |
| `bulk_create`, `bulk_update`, `bulk_destroy` | the same, `initial` with the inputs, records or query, and the options of `Ash.bulk_*`. The result is a `BulkResult` |
| `load :name, result(:post), [:author]` | `lazy?`, `strict?`, `reuse_values?`, `transform`, `actor`, .. |
| `change :name, set_attribute(:title, arg(:title))` | `initial`, `argument`, `where [validations]`, `only_when_valid?`, `fail_if_invalid?`. The result is a changeset |
| `transaction :name, [Post, Author]` | steps, `return`, `timeout` |
| `step :name` | `argument`, `run`, `compensate`, `undo`, `backoff`, `max_retries`, `transform`. `step :name, function` and `step :name, MyStep` (a `StepImpl<Value>`) are short for the implementation |
| `ash_step :name` | the same. `run` can return notifications next to the result, as `(result, notifications)`; types implement `AshStep` |
| `compose :name, OtherReactor` | `argument` for each input, `support_undo?`, `allow_async?` |
| `recurse :name, OtherReactor` | `argument`, `exit_condition \|result\| bool`, `max_iterations` |
| `map :name` | `source`, `batch_size`, `allow_async?`, `return`, steps, which also get every `argument` of the map. The result is a list |
| `switch :name` | `on`, `matches? \|value\| bool { steps  return :step }`, `default { .. }`, `allow_async?`. The result is `nil` without `return`, or when nothing matches |
| `group :name` | steps, `before_all \|arguments, context\| Ok((arguments, context))`, or the same with `steps` as the third of each, `after_all \|results\| ..`, `allow_async?` |
| `around :name, \|arguments, context, run\| .. { .. }` | steps, which `run()?` runs, `allow_async?`. `\|arguments, context, steps, run\|` calls `run(arguments, context, steps)?` |
| `collect :name` | `argument`, `transform`. The result is a map of the arguments |
| `template :name` | `argument`, `template "Hello {user.name}!"` |
| `flunk :name, "No {what}"` | `argument`. Always fails with a `ForcedFailure`, which has the arguments |
| `debug :name` | `argument`, `level :info`. Logs its arguments. The result is `nil` |

* `compensate` returns `Ok(())` when nothing can be done, or a `Compensation`: `retry()`,
  `resume_with(value)`. `run` can also return an `Outcome`, such as `Outcome::halt(value)`. `backoff
  |error, arguments, context|` returns an `Option<Duration>` to wait before the next try.
* `where` and `guard` of steps for actions see what upstream passes to the step: `arguments["input"]`
  is the input of the action, next to `initial`, `actor`, `tenant` and so on. For `flunk` they are the
  fields of `arguments["arguments"]`.
* A step inside of a `transaction`, `map` or other step can refer to the steps next to it, and to
  everything that its surroundings can refer to. Its own result is only visible next to it. Inside of a
  `group` or `around`, `input(..)` also refers to the arguments of that step.
* Errors are the ones of Reactor: a `Reactor.Error.Invalid.RunStepError` for a step that failed, and so
  on. `error.find(kind)` and `error.find_source::<MyError>()` find the reason.
* `middlewares { middleware MyMiddleware }` adds middleware; the last one is called first. The notifications
  of all steps are held back until the reactor is complete, and dropped when it fails. `Telemetry` sends the
  events `reactor.run` and `reactor.step.run` (or `guard`, `compensate`, `undo`, `process`), each with `start` and
  `stop`.

## Expressions

`expr!(...)`, and `expr(...)` inside of the DSLs:

```rust
expr!(title == "x" and (score > 1 or not is_nil(author_id)))
expr!(status in [:open, :closed] and status not in ^list)
expr!(author.name <> " " <> title)
expr!(exists(comments, body == ^arg(:body)) and author.exists(friends, id == ^actor(:id)))
expr!(count(comments, query: [filter: expr(likes > 10)]) > 1)      // inline aggregates
expr!(if score > 10 { "good" } else { "bad" })                     // or if(score > 10, do: .., else: ..)
expr!(cond { score > 10 => "good", true => "bad" })
expr!(full_name(separator: " ") == "a b")                          // calculation with arguments
expr!(metadata[:key][0] == 1)                                      // get_path
expr!(inserted_at > ago(7, :day) and type(score, :float) > 1.5)
expr!(%{total: score + 1})
```

`^` inserts something from outside: a template (`^actor(:id)`, `^actor([:org, :id])`, `^arg(:name)`,
`^context(:key)`, `^tenant()`, `^ref(:name)`, `^ref([:path], :name)`, `^atomic_ref(:name)`,
`^combinations(:name)`), or any Rust value: `^name`, `^(a + b)`, `^user.id()`.
Without the `^`, names are fields. `parent(..)`, `upsert_conflict(:field)` and `lazy(rust_fn)` work
as in Ash. In a many to many relationship, `parent(join_relationship.field)` is about the join record
of each related record: `sort [calc(parent(post_tags.position))]`.

Operators bind like in Elixir: `not a == b` is `(not a) == b`, but `not a in b` is `not (a in b)`.
More literals: `~D[2020-01-31]`, `~T[10:00:00]`, `~N[2020-01-31 10:00:00]`, `~U[2020-01-31 10:00:00Z]`,
`~w(a b)a`, `ci("case insensitive")`, and `"#{first} #{last}"`. `|>` works for functions. Paths to
resources and types need no `^`: `exists(Profile, ..)`, `count(Profile, ..)`, `type(x, Status)`,
`type(x, {:array, :string})`, `error(InvalidAttribute, %{field: :x})`. `fragment(f, a, b)` takes a
function of `&[Value]`. The text of `fragment("lower(?)", ^name)` has to be a literal without interpolation,
so that it can not contain input. It needs a data layer that knows SQL, such as [PostgreSQL](postgres.md#fragments-of-sql).

### Names that do not exist

`cargo ash verify`, `Resource::verify` and the [studio](studio.md) find names that do not exist: in expressions, also inside of
`exists` and inline aggregates, in the checks of policies, and in validations and changes. They say where, and which name is
similar:

```text
[blog::Post]
policies:
  The policy at src/blog.rs:41 has a wrong name: there is no field `ownr` on `blog::Post`. Did you mean `owner`?
```

What fails whenever it is used is an error. A rule that never applies, such as `policy action(:updat)`, is a warning, because a
fragment with rules for several resources can name something that only some of them have. Read these warnings: such a rule
protects nothing. Without `verify`, they are written to the log when the resource is used for the first time.

What Rust code does with names, for example `changeset.get_attribute("titel")` in a change, can not be seen from the outside.

What the less obvious ones expand to:

| Written | `Expr` |
| --- | --- |
| `a == 1`, `a in b` | `Call { operator: true, .. }` |
| `if`, `cond` | `Call` of `if` with three arguments: condition, value, else (`nil` when missing) |
| `metadata[:key][0]` | `Call` of `get_path` with the value and one list |
| `full_name(separator: " ")`, `count(comments, field: :x)` | `Call` with `named` arguments |
| `string_split(x, ",", trim?: true)` | built in functions get a last argument `Value::Keyword` instead |
| `[filter: expr(..)]` | `Value::Keyword` with a `Value::Expr` inside |
| `type(x, :string)` | the second argument is a `Value::Type` |
| `count(Profile)` | the first argument is `Expr::resource(..)`, read it with `as_resource` |
| `count(comments)`, `count(a.b)` | the first argument is an `Expr::Ref` |
| `error(InvalidAttribute, ..)` | the first argument is the full name, `:"Ash.Error.Changes.InvalidAttribute"` |
| `lazy(f)`, `fragment(f, ..)` | the first argument is a `Value::Function` |
| `-x` | `Call` of `-` with one argument |

## Other macros

```rust
enum_type! {
    pub Status { :draft, published: "Visible to everyone", archived: [label: "Old", description: ".."] }
}
// With names for people, which pages and APIs show in their language
enum_type! { pub Size { small: [labels: [ko: "작음", ja: "小", en: "Small", zh_TW: "小", zh_CN: "小"]], :large } }
new_type! { pub Email, subtype_of: :string, constraints: [match: r"@"] }
typed_struct! { pub Money { field :amount, :decimal, allow_nil?: false  field :currency, :string, default: "EUR" } }
signals! { pub BlogSignals { signal :post_created { phase :after_transaction  argument :id, :uuid, allow_nil?: false } } }
load![author, comments: [author: [name]], shout: { suffix: "?" }, title_length: {}, (query)]
```

These macros cover the declarative part. To replace behaviour, which Elixir does by overriding
functions of the module, define the type without a macro: `enums::enum_type` with an implementation
of `EnumType` (custom `match`, labels and descriptions), `NewTypeDef::into_type_with` with
`NewTypeOverrides` (custom constraints, casting, change hooks), and `TypedStructDef::into_type_with`
with a function that prepares the input of `new`. All of them are in `ash::types`.

## Built ins in macros

Calls such as `set_attribute(..)` after `change`, `validate`, `where`, `prepare`, `authorize_if` and
so on refer to the functions in `ash::resource::change::builtins`,
`ash::resource::validation::builtins`, `ash::resource::preparation::builtins` and
`ash::policy::checks`. Each one is a plain function. The macros know them from the table in
`crates/ash-macros/src/builtins.rs`, and pass exactly these types:

| Written | Passed as | Parameter type |
| --- | --- | --- |
| a name, `:title` | `Atom` | `impl Into<Atom>` |
| a name or list of names | `Vec<Atom>` | `Vec<Atom>` |
| a value, template or expression | `Expr` | `impl Into<Expr>` |
| a path of a function or a closure without arguments, as value (`Value::now`) | `Expr::Value(Value::Function(..))` of arity 0 | `impl Into<Expr>` |
| a callback | the closure | `impl Fn(..) + Send + Sync + 'static` |
| a load statement | `LoadStatement` | `impl Into<LoadStatement>` |
| a lock, `:for_update` or `"FOR SHARE"` | `LockType` | `impl Into<LockType>` |
| validations inside of `negate`, `any`, `all` | `Arc<dyn Validation>`, `Vec<Arc<dyn Validation>>` | |
| resources, signal modules | `ResourceRef`, `Vec<ResourceRef>`, `SignalsRef` | |
| an optional positional argument | `Option` of the above | `Option<Atom>`, ... |
| options | `Keyword`, empty when there are none | `Keyword`, last |

* In options, expressions are `Value::Expr`, nested keyword lists `Value::Keyword`, atoms
  `Value::Atom`, functions `Value::Function`.
* The result implements `IntoChange` / `IntoValidation` / `IntoPreparation` / `Into<CheckRef>`, usually
  as `Arc<dyn ..>`.
* Rust keywords and names with `?` are called differently: `match` is `matches`, `private_action?` is
  `private_action`.
* `authorize_if expr(..)` is `checks::expression(expr)`, and `validate expr(..), error_expr: expr(..)` is
  `validation::builtins::expression(condition, error)`.

The functions (`[..]` is optional, `opts` a `Keyword`):

* Changes: `after_action(f, opts)`, `after_transaction(f, opts)`, `atomic_set(name, value, opts)`,
  `atomic_update(name, value, opts)`, `before_action(f, opts)`, `before_transaction(f, opts)`,
  `cascade_destroy(name, opts)`, `cascade_update(name, opts)`, `debug_log([name])`,
  `ensure_selected(names)`, `filter(expr)`, `get_and_lock(lock, opts)`, `get_and_lock_for_update(opts)`,
  `increment(name, opts)`, `load(load)`, `manage_relationship(name, [name], opts)`,
  `optimistic_lock(name)`, `prevent_change(name)`, `relate_actor(name, opts)`, `select(names)`,
  `set_attribute(name, value, opts)`, `set_context(value)`, `set_new_attribute(name, value)`,
  `update_change(name, f)`.
* Validations: `absent(names, opts)`, `action_is(names)`, `all(validations)`, `any(validations)`,
  `argument_does_not_equal(name, value)`, `argument_equals(name, value)`, `argument_in(name, value)`,
  `attribute_does_not_equal(name, value)`, `attribute_equals(name, value)`, `attribute_in(name, value)`,
  `attributes_absent(names, opts)`, `attributes_present(names, opts)`, `byte_size(name, opts)`,
  `changing(name, opts)`, `compare(name, opts)`, `confirm(name, name)`, `data_one_of(name, value)`,
  `matches(name, "regex")`, `negate(validation)`, `numericality(name, opts)`, `one_of(name, value)`,
  `pre_flight_authorization()`, `present(names, opts)`, `required(names)`, `string_length(name, opts)`.
* Preparations: `after_action(f)`, `before_action(f)`, `build(opts)`, `set_context(value)`.
  `set_context` also takes a function of the subject, like the change: `set_context(|query| Ok(map!{..}))`.
  In generic actions, `build` has the options `arguments`, `context` and `load`.
* Checks: `accessing_from(resource, name)`, `action(names)`, `action_type(names)`, `actor_absent()`,
  `actor_attribute_equals(name, value)`, `actor_present()`, `always()`, `can_read(names, opts)`,
  `changing_attributes(keyword)`, `changing_relationship(name)`, `changing_relationships(names)`,
  `context_equals(names, value)`, `filtering_on([names], name)`, `just_created_with_action(name)`,
  `loading(name)`, `matches("description", f)`, `never()`, `private_action()`,
  `relates_to_actor_via(names, opts)`, `relating_to_actor(name)`, `resource(resources)`,
  `selecting(name)`, `signal_in(signals, name)`.

Anything else is Rust: `change MyChange`, `change MyChange::new(1)`, `change my_module::my_change()`, or a
function. Paths to functions and closures are wrapped by `change_fn`, `validation_fn`, `preparation_fn`,
`input_preparation_fn` (in generic actions), `calculation_fn`, `action_fn` or `manual_*_fn`.

A struct with fields is written like a module with options, and may be followed by a block as usual:

```rust
change {Slugify, attribute: :title, separator: "-", limit: 10} { where [changing(:title)] }
calculate :full_name, :string, {Concat, keys: [:first_name, :last_name]}
manual {TicketsAbove, threshold: 3, ..Default::default()}
```

Names, lists of names and texts are converted to the type of the field with `Into`, everything else is a
Rust expression.

Put `#[callbacks]` on implementations of `Change`, `Validation`, `Calculation`, the manual actions and
`Type`. Ash has to know which optional methods, such as `atomic` or `batch_change`, they define, and the
attribute writes the methods that say so (`is_atomic`, `has_batch_change`, ...).
