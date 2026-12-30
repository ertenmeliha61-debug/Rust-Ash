//! `documentation/topics/resources/validations.md`

use super::*;
use ash::resource::change::AtomicValidation;
use ash::resource::validation::{SubjectKind, Validation};
use ash::types::Atomic;
use std::cell::Cell;

const EMAIL: &str = r"^[^\s]+@[^\s]+\.[^\s]+$";

fn is_prime(number: i128) -> bool {
    number > 1 && !(2..number).any(|divisor| number % divisor == 0)
}
/// Works on changesets, also atomically.
pub struct IsPrime {
    field: Atom,
}
impl Validation for IsPrime {
    fn init(&self) -> Result<()> {
        if self.field.as_str().is_empty() {
            return Err("field must have a name!".into());
        }
        Ok(())
    }
    fn validate(&self, changeset: SubjectRef<'_>, _: &Context) -> Result<()> {
        match changeset.get_attribute(self.field).as_int() {
            Some(number) if !is_prime(number) => {
                Err(kw! { field: self.field, message: "must be prime" }.into())
            }
            _ => Ok(()),
        }
    }
    fn is_atomic(&self) -> bool {
        true
    }
    fn atomic(
        &self,
        _: SubjectRef<'_>,
        context: &Context,
    ) -> Result<Atomic<Vec<AtomicValidation>>> {
        let is_prime = |values: &[Value]| values[0].as_int().is_none_or(is_prime);
        let message = context.message.as_deref().unwrap_or("%{field} must be prime");
        Ok(Atomic::Atomic(vec![AtomicValidation {
            // The attributes that are involved in the validation
            fields: Some(vec![self.field]),
            // The condition that causes the error, about the new value or the current value
            condition: expr!(not (fragment(is_prime, ^atomic_ref(self.field)))),
            error: expr!(error(InvalidAttribute, %{
                field: ^self.field,
                // The value that caused the error
                value: ^atomic_ref(self.field),
                // The message to display
                message: ^message,
                vars: %{field: ^self.field}
            })),
        }]))
    }
}
/// Works on changesets and queries.
pub struct ValidEmail {
    field: Atom,
}
impl Validation for ValidEmail {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Changeset, SubjectKind::Query]
    }
    fn validate(&self, subject: SubjectRef<'_>, _: &Context) -> Result<()> {
        let value = match subject {
            SubjectRef::Changeset(changeset) => changeset.get_argument_or_attribute(self.field),
            SubjectRef::Query(query) => query.get_argument(self.field),
            SubjectRef::ActionInput(_) => unreachable!("not supported"),
        };
        match value.as_str() {
            Some(email) if !email.contains('@') => {
                Err(kw! { field: self.field, message: "must be a valid email" }.into())
            }
            _ => Ok(()),
        }
    }
}

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}
/// How often `Expensive` runs while `f` does.
fn expensive_calls<T>(f: impl FnOnce() -> T) -> (T, usize) {
    CALLS.set(0);
    let value = f();
    (value, CALLS.get())
}
struct Expensive;
impl Validation for Expensive {
    fn supports(&self) -> Vec<SubjectKind> {
        vec![SubjectKind::Changeset, SubjectKind::Query, SubjectKind::ActionInput]
    }
    fn validate(&self, _: SubjectRef<'_>, _: &Context) -> Result<()> {
        CALLS.set(CALLS.get() + 1);
        Ok(())
    }
}
fn expensive_external_validation() -> Expensive {
    Expensive
}

resource! {
    pub Person, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :email, :string, public?: true
        attribute :age, :integer, public?: true
        attribute :password, :string, public?: true
        attribute :first_name, :string, public?: true
        attribute :middle_name, :string, public?: true
        attribute :last_name, :string, public?: true
        attribute :lucky, :integer, public?: true
    }
    actions {
        default_accept :*
        create :create {
            primary? true
            validate match(:email, "@")
            validate compare(:age, greater_than_or_equal_to: 18) {
                message "must be over 18 to sign up"
            }
            validate byte_size(:password, max: 72)
            validate present(:last_name) {
                where [present(:first_name), present(:middle_name)]
                message "must also be supplied if setting first name and middle_name"
            }
            validate {IsPrime, field: :lucky}
            validate |changeset, _context| {
                if changeset.get_attribute("age") == Value::from(99) {
                    return Err("nobody is that old".into());
                }
                Ok(())
            }
        }
        update :update { primary? true  validate {IsPrime, field: :lucky} }
        update :with_message {
            validate {IsPrime, field: :lucky}, message: "has to be prime"
        }
        read :read { primary? true }
        // Read actions validate their arguments
        read :search {
            argument :email, :string
            argument :role, :string

            validate match(:email, r"^[^\s]+@[^\s]+\.[^\s]+$")
            validate one_of(:role, ["admin", "user", "moderator"])
        }
        read :search_by_email {
            argument :email, :string
            validate present(:email)
            // Only validate the format if there is an email
            validate match(:email, EMAIL) { only_when_valid? true }
            validate {ValidEmail, field: :email}
            validate expensive_external_validation() { only_when_valid? true }
        }
        // And generic actions, too
        action :send_notification, :boolean {
            argument :recipient_email, :string
            argument :priority, :atom

            validate match(:recipient_email, EMAIL)
            validate one_of(:priority, [:low, :medium, :high])
            run |_input, _context| Ok(true)
        }
        action :email_everybody {
            argument :email, :string
            validate {ValidEmail, field: :email}
            run |_input, _context| Ok(())
        }
    }
}

fn messages(errors: &[AshError]) -> Vec<String> {
    errors.iter().map(|error| error.message_text().lines().next().unwrap().to_owned()).collect()
}
fn person(input: Map) -> Changeset {
    Changeset::for_create(Person, "create", input, ())
}

#[test]
fn builtin_validations() {
    let input = map! { email: "zach", age: 17, password: "x".repeat(73) };
    assert_eq!(
        messages(&person(input).errors),
        [
            "Invalid value provided for email: must match ~r/@/.",
            "Invalid value provided for age: must be over 18 to sign up.",
            "Invalid value provided for password: must have byte size of no more than 72.",
        ]
    );
    assert!(person(map! { first_name: "a" }).valid);
    assert!(person(map! { first_name: "a", middle_name: "b", last_name: "c" }).valid);
    let errors = person(map! { first_name: "a", middle_name: "b" }).errors;
    let message = "must also be supplied if setting first name and middle_name";
    assert_eq!(messages(&errors), [format!("Invalid value provided for last_name: {message}.")]);
}

#[test]
fn queries_and_action_inputs() {
    let search = |input: Map| Query::new(Person).for_read("search", input, ()).errors;
    assert!(search(map! { email: "a@b.c", role: "admin" }).is_empty());
    assert_eq!(search(map! { email: "a@b", role: "boss" }).len(), 2);

    let send = |input: Map| {
        ash::run_action(ActionInput::for_action(Person, "send_notification", input, ()), ())
    };
    let input = map! { recipient_email: "a@b.c", priority: atom!("low") };
    assert_eq!(send(input).unwrap(), true.into());
    let error = send(map! { recipient_email: "a", priority: atom!("lowest") }).unwrap_err();
    assert_eq!(error.errors().len(), 2, "{error}");

    let input = ActionInput::for_action(Person, "email_everybody", map! { email: "a" }, ());
    let error = input.to_error().unwrap();
    assert!(error.has_kind(ErrorKind::UnsupportedSubject), "{error}");
}

#[test]
fn custom_validations() {
    assert!(person(map! { lucky: 7 }).valid);
    assert!(person(map! {}).valid);
    let errors = person(map! { lucky: 8 }).errors;
    assert_eq!(messages(&errors), ["Invalid value provided for lucky: must be prime."]);
    assert_eq!(errors[0].kind(), ErrorKind::InvalidAttribute);
    let errors = person(map! { age: 99 }).errors;
    assert!(errors[0].to_string().contains("nobody is that old"), "{errors:?}");
}

#[test]
fn atomic_validations() {
    let zach = ash::create(person(map! { lucky: 7 }), ()).unwrap();
    // The stored number is not a prime, which only the data layer knows
    let stale = create(Person, map! { lucky: 9 }).with("lucky", 7);
    let update = |action: &str| {
        let changeset = Changeset::for_update(&stale, action, map! { age: 20 }, ());
        ash::update(changeset, ()).unwrap_err().to_string()
    };
    let message = "Invalid value provided for lucky: :lucky must be prime.";
    assert!(update("update").contains(message), "{}", update("update"));
    let message = "Invalid value provided for lucky: has to be prime.";
    assert!(update("with_message").contains(message), "{}", update("with_message"));

    let query = Query::new(Person).filter(expr!(id == ^zach["id"].clone()));
    let options = opts! { return_errors: true };
    let result = ash::bulk_update(query.clone(), "update", map! { lucky: 11 }, options.clone());
    assert!(result.is_success(), "{result:?}");
    let result = ash::bulk_update(query, "update", map! { lucky: 12 }, options);
    assert_eq!(result.error_count, 1, "{result:?}");
}

#[test]
fn only_when_valid() {
    let search = |input: Map| {
        expensive_calls(|| Query::new(Person).for_read("search_by_email", input, ()).errors.len())
    };
    assert_eq!(search(map! {}), (1, 0));
    assert_eq!(search(map! { email: "a@b" }), (1, 0));
    assert_eq!(search(map! { email: "a" }), (2, 0));
    assert_eq!(search(map! { email: "a@b.c" }), (0, 1));
}

resource! {
    pub Thing, domain: Guides, data_layer: Ets;
    ets { private? true }
    attributes {
        uuid_primary_key :id
        attribute :foo, :integer, public?: true
        attribute :bar, :integer, public?: true
        attribute :baz, :integer, public?: true
        attribute :other_number, :integer, public?: true
        attribute :that_number, :integer, public?: true
        attribute :large_number, :integer, public?: true
        attribute :magic_number, :integer, public?: true
        attribute :worker_id, :uuid
    }
    actions {
        defaults [:read, create: :*, update: :*]
        default_accept :*
        create :unless_that_number {
            validate present(:other_number), where: absent(:that_number)
        }
        create :if_prime {
            validate present(:other_number) {
                where {IsPrime, field: :foo}
            }
        }
        create :if_large_and_magic {
            validate present(:other_number),
                where: [
                    numericality(:large_number, greater_than: 100),
                    one_of(:magic_number, [7, 13, 123])
                ]
        }
        create :action1 { skip_global_validations? false }
        create :delayed { delay_global_validations? true }
        destroy :destroy { primary? true }

        update :assign_worker {
            argument :worker_id, :uuid, allow_nil?: false
            require_atomic? false
            // Runs a query, so only run it on execution, inside the transaction
            validate WorkerIsActive {
                before_action? true
                only_when_valid? true
            }
            change set_attribute(:worker_id, ^arg(:worker_id))
        }
        update :assign_worker_atomically {
            argument :worker_id, :uuid, allow_nil?: false
            validate WorkerIsActive { before_action? true }
        }
    }
    validations {
        validate present([:foo, :bar], at_least: 1) {
            on [:create, :update]
            where present(:baz)
        }
        validate present([:foo, :bar], at_least: 2), on: :update
        validate present([:foo, :bar, :baz], at_least: 2), where: [action_is([:action1, :action2])]
        validate absent([:foo, :bar, :baz], exactly: 1), on: :destroy
        validate {IsPrime, field: :bar}, on: :create
    }
}
resource! {
    pub Worker, domain: Guides, data_layer: Ets;
    ets { private? true }
    actions { defaults [:read] }
    attributes { uuid_primary_key :id  attribute :active, :boolean }
}
struct WorkerIsActive;
impl Validation for WorkerIsActive {
    fn validate(&self, changeset: SubjectRef<'_>, _: &Context) -> Result<()> {
        CALLS.set(CALLS.get() + 1);
        let id = changeset.get_argument("worker_id");
        if ash::exists(Query::new(Worker).filter(expr!(id == ^id and active)), ())? {
            return Ok(());
        }
        Err(AshError::invalid_argument("worker_id", "is not active"))
    }
}

fn valid(action: &str, input: Map) -> bool {
    Changeset::for_create(Thing, action, input, ()).valid
}

#[test]
fn conditions() {
    assert!(!valid("unless_that_number", map! {}));
    assert!(valid("unless_that_number", map! { that_number: 1 }));
    assert!(valid("if_prime", map! { foo: 8 }));
    assert!(!valid("if_prime", map! { foo: 7 }));
    let large = map! { large_number: 101, magic_number: 13 };
    assert!(!valid("if_large_and_magic", large.clone()));
    assert!(valid("if_large_and_magic", large.clone().with("magic_number", 14)));
    assert!(valid("if_large_and_magic", large.with("other_number", 1)));
}

#[test]
fn global_validations() {
    assert!(valid("create", map! {}));
    assert!(!valid("create", map! { baz: 1 }));
    assert!(valid("create", map! { baz: 1, foo: 1 }));
    assert!(!valid("create", map! { bar: 8 }));
    assert!(!valid("action1", map! { foo: 1 }));
    assert!(valid("action1", map! { foo: 1, bar: 2 }));

    let destroy = |thing: &Record| Changeset::for_destroy(thing, "destroy", (), ()).valid;
    let thing = create(Thing, map! { foo: 1 });
    assert!(!Changeset::for_update(&thing, "update", (), ()).valid);
    assert!(Changeset::for_update(&thing, "update", map! { bar: 1 }, ()).valid);
    assert!(!destroy(&thing));
    assert!(destroy(&create(Thing, map! { foo: 1, bar: 1 })));

    // Every global validation runs later
    let changeset = Changeset::for_create(Thing, "delayed", map! { baz: 1 }, ());
    assert!(changeset.valid);
    assert!(ash::create(changeset, ()).is_err());
}

#[test]
fn validations_before_the_action() {
    let thing = create(Thing, map! { foo: 1, bar: 1 });
    let [active, lazy] = [true, false].map(|active| create(Worker, map! { active: active }));
    let assign = |worker: &Record| {
        let input = map! { worker_id: worker["id"].clone() };
        Changeset::for_update(&thing, "assign_worker", input, ())
    };
    let (changeset, calls) = expensive_calls(|| assign(&lazy));
    assert!(changeset.valid && calls == 0);
    let (error, calls) = expensive_calls(|| ash::update(changeset, ()).unwrap_err());
    assert_eq!(calls, 1);
    assert_eq!(error.errors()[0].kind(), ErrorKind::InvalidArgument, "{error}");
    let updated = ash::update(assign(&active), ()).unwrap();
    assert_eq!(updated["worker_id"], active["id"]);

    // Not when another validation failed already
    let changeset = assign(&active).add_error("not today");
    assert_eq!(expensive_calls(|| ash::update(changeset, ()).is_err()), (true, 0));

    let input = map! { worker_id: active["id"].clone() };
    let changeset = Changeset::for_update(&thing, "assign_worker_atomically", input.clone(), ());
    let error = ash::update(changeset, ()).unwrap_err();
    assert!(error.has_kind(ErrorKind::MustBeAtomic), "{error}");
    let options = opts! { return_errors: true };
    let result = ash::bulk_update(Thing, "assign_worker", input, options.clone());
    assert!(!result.is_success());
    let options = Opts { strategy: Some(vec![ash::resource::BulkStrategy::Stream]), ..options };
    let input = map! { worker_id: active["id"].clone() };
    let result = ash::bulk_update(Thing, "assign_worker", input, options);
    assert!(result.is_success(), "{result:?}");
}
