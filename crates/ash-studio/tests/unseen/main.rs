//! Ways to write the same thing, which all take money from a wallet: `UPDATE wallets SET ..`. The studio should show
//! that, or say that there is something it could not follow.
#![allow(clippy::redundant_closure)]

mod alpha;
mod north;
mod south;
mod zeta;

use ash::prelude::*;
use ash_api::Api;
use ash_studio::Studio;
use serde_json::Value as Json;
use zeta::pay;
use zeta::settle as finish;

domain! { pub Shop; resources { resource Wallet } }
resource! {
    pub Wallet, domain: Shop, data_layer: Ets;
    attributes { uuid_primary_key :id }
    actions {
        action :a01_function, :integer { run |_, _| take() }
        action :a02_path_of_type, :integer { run |_, _| Till::take_one(&Till) }
        action :a03_method_of_variable, :integer { run method_of_variable }
        action :a04_method_of_parameter, :integer { run |_, _| method_of_parameter(&Till) }
        action :a05_method_of_field, :integer { run |_, _| Desk::open(&desk()) }
        action :a06_method_of_call, :integer { run |_, _| new_till().take_one() }
        action :a07_static_service, :integer { run |_, _| TILL.take_one() }
        action :a08_trait_object, :integer { run trait_object }
        action :a09_generic, :integer { run |_, _| generic(&Till) }
        action :a10_function_value, :integer { run function_value }
        action :a11_renamed_import, :integer { run |_, _| finish() }
        action :a12_own_macro, :integer { run |_, _| charge!() }
        action :a13_sql_in_variable, :integer { run sql_in_variable }
        action :a14_sql_put_together, :integer { run sql_put_together }
        action :a15_self_method, :integer { run |_, _| Desk::plain(&desk()) }
        action :a16_self_method_with_call_in_argument, :integer { run |_, _| Desk::busy(&desk()) }
        action :a17_self_method_of_two_types, :integer { run |_, _| Desk::shared(&desk()) }
        action :a18_same_module_name_twice, :integer { run |_, _| south::store::remove() }
        action :a19_deep, :integer { run |_, _| deep_1() }
        action :a20_after_a_long_function, :integer { run |_, _| { long_function()?; take() } }
        action :b01_second_call_in_an_expression, :integer { run second_call }
        action :b02_imported_function, :integer { run |_, _| pay() }
        action :b03_closure_that_never_runs, :integer { run |_, _| never(|| take()) }
    }
}

/// Stands for a database.
pub fn execute(_: &str) -> Result<Value> {
    Ok(1.into())
}
fn take() -> Result<Value> {
    execute("UPDATE wallets SET energy = energy - 1")
}

pub struct Till;
impl Till {
    fn take_one(&self) -> Result<Value> {
        execute("UPDATE wallets SET energy = energy - 1")
    }
}
static TILL: Till = Till;
fn new_till() -> Till {
    Till
}
fn method_of_variable(_: &ActionInput, _: &Context) -> Result<Value> {
    let till = Till;
    till.take_one()
}
/// Closes the day.
fn method_of_parameter(till: &Till) -> Result<Value> {
    till.take_one()
}
fn desk() -> Desk {
    Desk { till: Till }
}
struct Desk {
    till: Till,
}
impl Desk {
    fn open(&self) -> Result<Value> {
        self.till.take_one()
    }
    fn plain(&self) -> Result<Value> {
        self.withdraw(1)
    }
    fn busy(&self) -> Result<Value> {
        self.withdraw(price()?)
    }
    fn withdraw(&self, _: i64) -> Result<Value> {
        execute("UPDATE wallets SET energy = energy - 1")
    }
    fn shared(&self) -> Result<Value> {
        self.close()
    }
    fn close(&self) -> Result<Value> {
        execute("UPDATE wallets SET energy = energy - 1")
    }
}
struct Door;
impl Door {
    #[allow(dead_code)]
    fn close(&self) {}
}
fn price() -> Result<i64> {
    execute("SELECT cost FROM prices").map(|_| 1)
}

trait Purse {
    fn withdraw_all(&self) -> Result<Value>;
}
impl Purse for Till {
    fn withdraw_all(&self) -> Result<Value> {
        execute("UPDATE wallets SET energy = energy - 1")
    }
}
fn trait_object(_: &ActionInput, _: &Context) -> Result<Value> {
    let purse: Box<dyn Purse> = Box::new(Till);
    purse.withdraw_all()
}
fn generic<P: Purse>(purse: &P) -> Result<Value> {
    purse.withdraw_all()
}
fn function_value(_: &ActionInput, _: &Context) -> Result<Value> {
    let charge: fn() -> Result<Value> = take;
    charge()
}
#[macro_export]
macro_rules! charge {
    () => {
        take()
    };
}
fn sql_in_variable(_: &ActionInput, _: &Context) -> Result<Value> {
    let sql = "UPDATE wallets SET energy = energy - 1";
    execute(sql)
}
fn sql_put_together(_: &ActionInput, _: &Context) -> Result<Value> {
    let mut sql = String::from("UPDATE wallets");
    sql.push_str(" SET energy = energy - 1");
    execute(&sql)
}
fn second_call(_: &ActionInput, _: &Context) -> Result<Value> {
    Ok((price()? + TILL.take_one()?.as_int().unwrap_or(0) as i64).into())
}
fn never(_: impl FnOnce() -> Result<Value>) -> Result<Value> {
    Ok(0.into())
}
/// Step 1.
fn deep_1() -> Result<Value> {
    deep_2()
}
/// Step 2.
fn deep_2() -> Result<Value> {
    deep_3()
}
/// Step 3.
fn deep_3() -> Result<Value> {
    deep_4()
}
/// Step 4.
fn deep_4() -> Result<Value> {
    deep_5()
}
/// Step 5.
fn deep_5() -> Result<Value> {
    deep_6()
}
/// Step 6.
fn deep_6() -> Result<Value> {
    deep_7()
}
/// Step 7.
fn deep_7() -> Result<Value> {
    deep_8()
}
/// Step 8.
fn deep_8() -> Result<Value> {
    take()
}
fn long_function() -> Result<()> {
    execute("SELECT price_0 FROM prices")?;
    execute("SELECT price_1 FROM prices")?;
    execute("SELECT price_2 FROM prices")?;
    execute("SELECT price_3 FROM prices")?;
    execute("SELECT price_4 FROM prices")?;
    execute("SELECT price_5 FROM prices")?;
    execute("SELECT price_6 FROM prices")?;
    execute("SELECT price_7 FROM prices")?;
    execute("SELECT price_8 FROM prices")?;
    execute("SELECT price_9 FROM prices")?;
    execute("SELECT price_10 FROM prices")?;
    execute("SELECT price_11 FROM prices")?;
    execute("SELECT price_12 FROM prices")?;
    execute("SELECT price_13 FROM prices")?;
    execute("SELECT price_14 FROM prices")?;
    execute("SELECT price_15 FROM prices")?;
    execute("SELECT price_16 FROM prices")?;
    execute("SELECT price_17 FROM prices")?;
    execute("SELECT price_18 FROM prices")?;
    execute("SELECT price_19 FROM prices")?;
    execute("SELECT price_20 FROM prices")?;
    execute("SELECT price_21 FROM prices")?;
    execute("SELECT price_22 FROM prices")?;
    execute("SELECT price_23 FROM prices")?;
    execute("SELECT price_24 FROM prices")?;
    execute("SELECT price_25 FROM prices")?;
    execute("SELECT price_26 FROM prices")?;
    execute("SELECT price_27 FROM prices")?;
    execute("SELECT price_28 FROM prices")?;
    execute("SELECT price_29 FROM prices")?;
    execute("SELECT price_30 FROM prices")?;
    execute("SELECT price_31 FROM prices")?;
    execute("SELECT price_32 FROM prices")?;
    execute("SELECT price_33 FROM prices")?;
    execute("SELECT price_34 FROM prices")?;
    execute("SELECT price_35 FROM prices")?;
    execute("SELECT price_36 FROM prices")?;
    execute("SELECT price_37 FROM prices")?;
    execute("SELECT price_38 FROM prices")?;
    execute("SELECT price_39 FROM prices")?;
    execute("SELECT price_40 FROM prices")?;
    execute("SELECT price_41 FROM prices")?;
    execute("SELECT price_42 FROM prices")?;
    execute("SELECT price_43 FROM prices")?;
    execute("SELECT price_44 FROM prices")?;
    execute("SELECT price_45 FROM prices")?;
    execute("SELECT price_46 FROM prices")?;
    execute("SELECT price_47 FROM prices")?;
    execute("SELECT price_48 FROM prices")?;
    execute("SELECT price_49 FROM prices")?;
    execute("SELECT price_50 FROM prices")?;
    execute("SELECT price_51 FROM prices")?;
    execute("SELECT price_52 FROM prices")?;
    execute("SELECT price_53 FROM prices")?;
    execute("SELECT price_54 FROM prices")?;
    execute("SELECT price_55 FROM prices")?;
    execute("SELECT price_56 FROM prices")?;
    execute("SELECT price_57 FROM prices")?;
    execute("SELECT price_58 FROM prices")?;
    execute("SELECT price_59 FROM prices")?;
    execute("SELECT price_60 FROM prices")?;
    execute("SELECT price_61 FROM prices")?;
    execute("SELECT price_62 FROM prices")?;
    execute("SELECT price_63 FROM prices")?;
    execute("SELECT price_64 FROM prices")?;
    execute("SELECT price_65 FROM prices")?;
    execute("SELECT price_66 FROM prices")?;
    execute("SELECT price_67 FROM prices")?;
    execute("SELECT price_68 FROM prices")?;
    execute("SELECT price_69 FROM prices")?;
    execute("SELECT price_70 FROM prices")?;
    execute("SELECT price_71 FROM prices")?;
    execute("SELECT price_72 FROM prices")?;
    execute("SELECT price_73 FROM prices")?;
    execute("SELECT price_74 FROM prices")?;
    execute("SELECT price_75 FROM prices")?;
    execute("SELECT price_76 FROM prices")?;
    execute("SELECT price_77 FROM prices")?;
    execute("SELECT price_78 FROM prices")?;
    execute("SELECT price_79 FROM prices")?;
    execute("SELECT price_80 FROM prices")?;
    execute("SELECT price_81 FROM prices")?;
    execute("SELECT price_82 FROM prices")?;
    execute("SELECT price_83 FROM prices")?;
    execute("SELECT price_84 FROM prices")?;
    execute("SELECT price_85 FROM prices")?;
    execute("SELECT price_86 FROM prices")?;
    execute("SELECT price_87 FROM prices")?;
    execute("SELECT price_88 FROM prices")?;
    execute("SELECT price_89 FROM prices")?;
    execute("SELECT price_90 FROM prices")?;
    execute("SELECT price_91 FROM prices")?;
    execute("SELECT price_92 FROM prices")?;
    execute("SELECT price_93 FROM prices")?;
    execute("SELECT price_94 FROM prices")?;
    execute("SELECT price_95 FROM prices")?;
    execute("SELECT price_96 FROM prices")?;
    execute("SELECT price_97 FROM prices")?;
    execute("SELECT price_98 FROM prices")?;
    execute("SELECT price_99 FROM prices")?;
    execute("SELECT price_100 FROM prices")?;
    execute("SELECT price_101 FROM prices")?;
    execute("SELECT price_102 FROM prices")?;
    execute("SELECT price_103 FROM prices")?;
    execute("SELECT price_104 FROM prices")?;
    execute("SELECT price_105 FROM prices")?;
    execute("SELECT price_106 FROM prices")?;
    execute("SELECT price_107 FROM prices")?;
    execute("SELECT price_108 FROM prices")?;
    execute("SELECT price_109 FROM prices")?;
    execute("SELECT price_110 FROM prices")?;
    execute("SELECT price_111 FROM prices")?;
    execute("SELECT price_112 FROM prices")?;
    execute("SELECT price_113 FROM prices")?;
    execute("SELECT price_114 FROM prices")?;
    execute("SELECT price_115 FROM prices")?;
    execute("SELECT price_116 FROM prices")?;
    execute("SELECT price_117 FROM prices")?;
    execute("SELECT price_118 FROM prices")?;
    execute("SELECT price_119 FROM prices")?;
    execute("SELECT price_120 FROM prices")?;
    execute("SELECT price_121 FROM prices")?;
    execute("SELECT price_122 FROM prices")?;
    execute("SELECT price_123 FROM prices")?;
    execute("SELECT price_124 FROM prices")?;
    execute("SELECT price_125 FROM prices")?;
    execute("SELECT price_126 FROM prices")?;
    execute("SELECT price_127 FROM prices")?;
    execute("SELECT price_128 FROM prices")?;
    execute("SELECT price_129 FROM prices")?;
    execute("SELECT price_130 FROM prices")?;
    execute("SELECT price_131 FROM prices")?;
    execute("SELECT price_132 FROM prices")?;
    execute("SELECT price_133 FROM prices")?;
    execute("SELECT price_134 FROM prices")?;
    execute("SELECT price_135 FROM prices")?;
    execute("SELECT price_136 FROM prices")?;
    execute("SELECT price_137 FROM prices")?;
    execute("SELECT price_138 FROM prices")?;
    execute("SELECT price_139 FROM prices")?;
    execute("SELECT price_140 FROM prices")?;
    execute("SELECT price_141 FROM prices")?;
    execute("SELECT price_142 FROM prices")?;
    execute("SELECT price_143 FROM prices")?;
    execute("SELECT price_144 FROM prices")?;
    execute("SELECT price_145 FROM prices")?;
    execute("SELECT price_146 FROM prices")?;
    execute("SELECT price_147 FROM prices")?;
    execute("SELECT price_148 FROM prices")?;
    execute("SELECT price_149 FROM prices")?;
    execute("SELECT price_150 FROM prices")?;
    execute("SELECT price_151 FROM prices")?;
    execute("SELECT price_152 FROM prices")?;
    execute("SELECT price_153 FROM prices")?;
    execute("SELECT price_154 FROM prices")?;
    execute("SELECT price_155 FROM prices")?;
    execute("SELECT price_156 FROM prices")?;
    execute("SELECT price_157 FROM prices")?;
    execute("SELECT price_158 FROM prices")?;
    execute("SELECT price_159 FROM prices")?;
    execute("SELECT price_160 FROM prices")?;
    execute("SELECT price_161 FROM prices")?;
    execute("SELECT price_162 FROM prices")?;
    execute("SELECT price_163 FROM prices")?;
    execute("SELECT price_164 FROM prices")?;
    execute("SELECT price_165 FROM prices")?;
    execute("SELECT price_166 FROM prices")?;
    execute("SELECT price_167 FROM prices")?;
    execute("SELECT price_168 FROM prices")?;
    execute("SELECT price_169 FROM prices")?;
    execute("SELECT price_170 FROM prices")?;
    execute("SELECT price_171 FROM prices")?;
    execute("SELECT price_172 FROM prices")?;
    execute("SELECT price_173 FROM prices")?;
    execute("SELECT price_174 FROM prices")?;
    execute("SELECT price_175 FROM prices")?;
    execute("SELECT price_176 FROM prices")?;
    execute("SELECT price_177 FROM prices")?;
    execute("SELECT price_178 FROM prices")?;
    execute("SELECT price_179 FROM prices")?;
    execute("SELECT price_180 FROM prices")?;
    execute("SELECT price_181 FROM prices")?;
    execute("SELECT price_182 FROM prices")?;
    execute("SELECT price_183 FROM prices")?;
    execute("SELECT price_184 FROM prices")?;
    execute("SELECT price_185 FROM prices")?;
    execute("SELECT price_186 FROM prices")?;
    execute("SELECT price_187 FROM prices")?;
    execute("SELECT price_188 FROM prices")?;
    execute("SELECT price_189 FROM prices")?;
    execute("SELECT price_190 FROM prices")?;
    execute("SELECT price_191 FROM prices")?;
    execute("SELECT price_192 FROM prices")?;
    execute("SELECT price_193 FROM prices")?;
    execute("SELECT price_194 FROM prices")?;
    execute("SELECT price_195 FROM prices")?;
    execute("SELECT price_196 FROM prices")?;
    execute("SELECT price_197 FROM prices")?;
    execute("SELECT price_198 FROM prices")?;
    execute("SELECT price_199 FROM prices")?;
    Ok(())
}

fn has(nodes: &Json, is: &dyn Fn(&Json) -> bool) -> bool {
    nodes.as_array().into_iter().flatten().any(|node| {
        is(node)
            || node["branches"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|branch| has(&branch["nodes"], is))
    })
}
fn text(node: &Json) -> &str {
    // A doc comment is only a text, everything else a phrase
    node["title"]["text"].as_str().or(node["title"].as_str()).unwrap_or_default()
}
/// `UPDATE wallets` is shown, or there is a node that says that something could not be followed. Change `unseen` to
/// whatever such a node is called.
fn is_honest(node: &Json) -> bool {
    (node["kind"] == "sql" && text(node).contains("Change wallets")) || node["kind"] == "unseen"
}
fn logic() -> Vec<(String, Json)> {
    let studio =
        Studio::new(Api::new([(Wallet, "a01_function")]).unwrap()).domains([Shop::domain()]);
    let document = studio.blueprint();
    let of = |action: &Json| {
        let steps = action["stages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|stage| stage["steps"].as_array().unwrap());
        let logic: Vec<Json> =
            steps.flat_map(|step| step["logic"].as_array().cloned().unwrap_or_default()).collect();
        (action["name"].as_str().unwrap().to_owned(), Json::from(logic))
    };
    document["actions"].as_array().unwrap().iter().map(of).collect()
}

#[test]
fn every_charge_is_shown_or_marked() {
    let actions = logic().into_iter().filter(|(name, _)| name != "b03_closure_that_never_runs");
    let hidden: Vec<String> =
        actions.filter(|(_, logic)| !has(logic, &is_honest)).map(|(name, _)| name).collect();
    assert!(hidden.is_empty(), "{} are not shown:\n{}", hidden.len(), hidden.join("\n"));
}
#[test]
fn an_import_leads_to_the_function_that_is_imported() {
    let (_, logic) = logic().into_iter().find(|(name, _)| name == "b02_imported_function").unwrap();
    // `use zeta::pay`, but this is what `alpha::pay` says
    assert!(
        !has(&logic, &|node| text(node) == "Only looks at the balance"),
        "the studio shows `alpha::pay`"
    );
}
#[test]
fn a_closure_belongs_to_the_function_that_gets_it() {
    let (_, logic) =
        logic().into_iter().find(|(name, _)| name == "b03_closure_that_never_runs").unwrap();
    let first = &logic[0];
    assert!(
        !text(first).contains("take"),
        "`take()` is the first thing that happens, but it never runs"
    );
}
