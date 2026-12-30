//! `documentation/dsls/DSL-Ash.DataLayer.Ets.md` and `DSL-Ash.DataLayer.Mnesia.md`

use super::*;
use ash::data_layer::ets::Ets;
use ash::data_layer::mnesia::Mnesia;

macro_rules! posts {
    ($($(#[$doc:meta])* $name:ident, $data_layer:ident { $($options:tt)* })*) => {$(
        resource! {
            pub $name, domain: Guides, data_layer: $data_layer;
            $($options)*
            actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
            attributes {
                uuid_primary_key :id
                attribute :title, :string, public?: true
            }
        }
    )*};
}
posts! {
    Private, Ets { ets { private? true } }
    Shared, Ets { ets { table :guides_shared_posts } }
    SameTable, Ets { ets { table :guides_shared_posts } }
    Grouped, Ets { ets { transaction_group :guides_group  private? true } }
    AlsoGrouped, Ets { ets { transaction_group :guides_group  private? true } }
    OnMnesia, Mnesia { mnesia { table :guides_custom_table } }
}
resource! {
    /// Its writes enforce the identity, so it needs no `pre_check_with`.
    pub Unique, domain: Guides, data_layer: Ets;
    ets { private? true  transaction_group :guides_group }
    actions { default_accept :*  defaults [:read, :destroy, create: :*, update: :*] }
    attributes {
        uuid_primary_key :id
        attribute :title, :string, public?: true
    }
    identities { identity :title, [:title] }
}

fn write<T: ResourceModule>(_: T, title: &str) -> Result<Record> {
    ash::create_input(T::resource(), map! { title: title }, ())
}
fn count<T: ResourceModule>(_: T) -> usize {
    ash::count(T::resource(), ()).unwrap()
}

#[test]
fn private_tables_belong_to_a_thread() {
    write(Private, "a").unwrap();
    let elsewhere = std::thread::spawn(|| {
        write(Private, "b").unwrap();
        write(Private, "c").unwrap();
        count(Private)
    });
    assert_eq!((elsewhere.join().unwrap(), count(Private)), (2, 1));
}

#[test]
fn names_of_tables() {
    assert_eq!(Ets::table(Private::resource()), Private::resource().name());
    assert_eq!(Ets::table(Shared::resource()), atom!("guides_shared_posts"));
    write(Shared, "a").unwrap();
    // Both use the same table, from every thread.
    assert_eq!(std::thread::spawn(|| count(SameTable)).join().unwrap(), 1);
}

#[test]
fn transactions_of_a_group() {
    let resources = [Grouped::resource(), Private::resource()];
    let failed = ash::transact(&resources, || {
        write(Grouped, "a")?;
        write(AlsoGrouped, "b")?;
        assert_eq!((count(Grouped), count(AlsoGrouped)), (1, 1));
        write(Private, "not in the group")?;
        Err::<(), AshError>("rolled back".into())
    });
    assert!(failed.is_err());
    assert_eq!((count(Grouped), count(AlsoGrouped), count(Private)), (0, 0, 1));
}

#[test]
fn identities_of_a_group() {
    let first = write(Unique, "a").unwrap();
    let error = write(Unique, "a").unwrap_err();
    assert!(error.to_string().contains("title: has already been taken"), "{error}");
    ash::destroy(&first, ()).unwrap();
    write(Unique, "a").unwrap();
}

#[test]
fn mnesia() {
    let _running = crate::support::start_mnesia(&[OnMnesia::resource()]);
    assert_eq!(Mnesia::table(OnMnesia::resource()), atom!("guides_custom_table"));
    let post = write(OnMnesia, "a").unwrap();
    let query = Query::new(OnMnesia::resource()).filter(expr!(title == "a"));
    assert_eq!(read(query, "id"), [post["id"].clone()]);
    let failed = ash::transact(&[OnMnesia::resource()], || {
        ash::update_input(&post, map! { title: "b" }, ())?;
        Err::<(), AshError>("rolled back".into())
    });
    assert!(failed.is_err());
    assert_eq!(read(OnMnesia, "title"), texts(["a"]));
    ash::destroy(&post, ()).unwrap();
}
