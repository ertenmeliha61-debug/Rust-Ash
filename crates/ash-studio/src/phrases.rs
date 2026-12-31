//! The texts that the studio writes itself.
//!
//! The page has them in several languages, by their ids. So a text in the document is not only a sentence, but
//! also which one it is, and what was filled in. What developers have written stays as it is.
//!
//! Sentences are made of others: `Check that {claim}` with `{name} is {value}`. A claim has to fit into
//! [`CHECK`], and after "only when" on the page.

use ash::describe::{self, Said};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt;

/// A text for people.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum Text {
    /// Names, code, and what developers have written. The same in all languages.
    Own(String),
    Known(Sentence),
    /// What an extension says about itself, in several languages.
    Said(Spoken),
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Sentence {
    pub phrase: String,
    /// In English, for everybody who reads the document without the page.
    pub text: String,
    pub values: BTreeMap<&'static str, Filling>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Spoken {
    /// In English, with everything filled in.
    pub text: String,
    /// By language, with `{names}` for the values.
    pub texts: BTreeMap<String, String>,
    pub values: BTreeMap<&'static str, Filling>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum Filling {
    Text(Text),
    Several(Several),
}
/// How several texts belong together, which each language says in its own way.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Several {
    All(Vec<Text>),
    Any(Vec<Text>),
    /// Only one after the other.
    List(Vec<Text>),
}

impl Text {
    pub fn own(text: impl Into<String>) -> Text {
        Text::Own(text.into())
    }
    /// What was filled into a phrase, if this is that phrase.
    pub fn value_of(&self, phrase: Phrase, name: &str) -> Option<&Filling> {
        match self {
            Text::Known(sentence) if self.is(phrase) => sentence.values.get(name),
            _ => None,
        }
    }
    pub fn is(&self, phrase: Phrase) -> bool {
        matches!(self, Text::Known(sentence) if sentence.phrase == phrase.id())
    }
}
impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Text::Own(text)
            | Text::Known(Sentence { text, .. })
            | Text::Said(Spoken { text, .. }) => f.write_str(text),
        }
    }
}
impl fmt::Display for Filling {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (texts, last) = match self {
            Filling::Text(text) => return text.fmt(f),
            Filling::Several(Several::All(texts)) => (texts, " and "),
            Filling::Several(Several::Any(texts)) => (texts, " or "),
            Filling::Several(Several::List(texts)) => (texts, ", "),
        };
        for (index, text) in texts.iter().enumerate() {
            let is_last = index + 1 == texts.len();
            match index {
                0 => write!(f, "{text}")?,
                _ => write!(f, "{}{text}", if is_last { last } else { ", " })?,
            }
        }
        Ok(())
    }
}
impl From<String> for Text {
    fn from(text: String) -> Self {
        Text::Own(text)
    }
}
impl From<&Said> for Text {
    fn from(said: &Said) -> Self {
        let value = |(name, value): &(&'static str, describe::Filling)| {
            let value = match value {
                describe::Filling::Code(code) => Text::own(code),
                describe::Filling::Said(said) => said.into(),
            };
            (*name, Filling::Text(value))
        };
        let texts = said.texts.iter().map(|(name, text)| (name.to_owned(), text.to_owned()));
        Text::Said(Spoken {
            text: said.text("en"),
            texts: texts.collect(),
            values: said.values.iter().map(value).collect(),
        })
    }
}
impl From<Phrase> for Text {
    fn from(phrase: Phrase) -> Self {
        phrase.with([])
    }
}
impl From<Phrase> for Filling {
    fn from(phrase: Phrase) -> Self {
        Filling::Text(phrase.into())
    }
}
impl From<Text> for Filling {
    fn from(text: Text) -> Self {
        Filling::Text(text)
    }
}
impl From<String> for Filling {
    fn from(text: String) -> Self {
        Filling::Text(Text::Own(text))
    }
}
impl From<&str> for Filling {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}
impl From<Several> for Filling {
    fn from(several: Several) -> Self {
        match several {
            Several::All(mut texts) | Several::Any(mut texts) | Several::List(mut texts)
                if texts.len() == 1 =>
            {
                Filling::Text(texts.remove(0))
            }
            several => Filling::Several(several),
        }
    }
}
fn owned(names: impl IntoIterator<Item = impl fmt::Display>) -> Vec<Text> {
    names.into_iter().map(|name| Text::Own(name.to_string())).collect()
}
/// `a, b and c`
pub(crate) fn all(names: impl IntoIterator<Item = impl fmt::Display>) -> Filling {
    Several::All(owned(names)).into()
}
/// `a, b or c`
pub(crate) fn any(names: impl IntoIterator<Item = impl fmt::Display>) -> Filling {
    Several::Any(owned(names)).into()
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Phrase {
    name: &'static str,
    english: &'static str,
}
impl Phrase {
    pub fn id(self) -> String {
        self.name.to_ascii_lowercase()
    }
    /// The sentence with something in the place of each `{name}`.
    pub fn with<const N: usize>(self, values: [(&'static str, Filling); N]) -> Text {
        let values = BTreeMap::from(values);
        let mut text = String::new();
        let mut rest = self.english;
        while let Some((before, after)) = rest.split_once('{') {
            let (name, after) = after.split_once('}').expect("the phrases are tested");
            text.push_str(before);
            let value = values.get(name);
            debug_assert!(value.is_some(), "`{}` needs a `{name}`", self.name);
            text.push_str(&value.map(Filling::to_string).unwrap_or_default());
            rest = after;
        }
        text.push_str(rest);
        Text::Known(Sentence { phrase: self.id(), text, values })
    }
}

macro_rules! phrases {
    ($($name:ident = $english:literal;)*) => {
        $(pub(crate) const $name: Phrase = Phrase { name: stringify!($name), english: $english };)*
        #[cfg(test)]
        const EVERY: &[Phrase] = &[$($name),*];
    };
}
phrases! {
    // Stages
    CHECK_INPUT = "Check the input";
    CHECK_INPUT_WHY = "Values are converted to the types that they are declared with.";
    BUILD_QUERY = "Build the query";
    CHECK_RULES = "Check the rules";
    DECIDE_CHANGES = "Decide what changes";
    NOTHING_READ_YET = "Nothing is read yet. Everything that is wrong is reported together.";
    NOTHING_WRITTEN_YET = "Nothing is written yet. Everything that is wrong is reported together.";
    CHECK_POLICIES = "Check who may do this";
    CHECK_POLICIES_WHY = "Only asked when nothing was wrong before.";
    CHECK_POLICIES_CALLED = "Only asked when nothing was wrong before, and never when it starts by itself.";
    BEFORE_TRANSACTION = "Before the transaction";
    BEFORE_READ = "Before the read";
    READ = "Read";
    AFTER_READ = "After the read";
    BEFORE_RUN = "Before it runs";
    RUN = "Run";
    AFTER_RUN = "After it ran";
    BEFORE_WRITE = "Before the write";
    WRITE = "Write";
    AFTER_WRITE = "After the write";
    AT_THE_END = "At the very end";
    AT_THE_END_WHY = "Also runs when something has failed.";
    ERROR_HANDLER = "When it fails, decide which error the caller gets";
    MODIFY_QUERY = "Change the query right before it is sent";
    TELL_OTHERS = "Tell others";
    TELL_OTHERS_WHY = "Only when it has worked.";
    ANSWER = "Answer";

    BEFORE_ALL = "Before anything else";
    BEFORE_START = "Right before it starts";
    ONCE_WORKED = "Once it has worked";
    ONCE_WORKED_WHY = "After the transaction, when nothing can be undone any more.";

    // Input
    SIGNED_IN_REQUIRED = "Check that somebody is signed in";
    FIND_BY_KEY = "Find {resource} by its key";
    CONVERT = "Convert {name} to {type}";
    FILL_DEFAULTS = "Fill in defaults";
    FILL_GENERATED = "Fill in generated values";

    // Changes
    A_FUNCTION = "Call a function";
    SET = "Set {name}";
    SET_TO = "Set {name} to {value}";
    CALCULATE = "Calculate {name}";
    NOW = "the current time";
    NEW_UUID = "a new UUID";
    FUNCTION_RESULT = "the result of a function";
    ARGUMENT = "the argument {name}";
    ACTOR = "the actor";
    ACTOR_FIELD = "{name} of the actor";
    TENANT = "the tenant";
    INCREASE = "Increase {name} by {amount}";
    REFUSE_OUTDATED = "Refuse it when somebody else was faster";
    KEEP = "Leave {name} as it is";
    CHANGE_WITH_FUNCTION = "Change the new {name} with a function";
    WRITE_LOG = "Write to the log";
    ONLY_MATCHING_RECORD = "Only change the record when it matches";
    LOAD = "Load {names}";
    SELECT = "Select {names}";
    SET_CONTEXT = "Set the context";
    LOCK = "Read the record again and lock it";
    MANAGE = "Create, change or remove related {name}";
    RELATE_ACTOR = "Set the actor as {name}";
    DESTROY_RELATED = "Destroy the related {name}";
    UPDATE_RELATED = "Update the related {name}";
    EMIT = "Emit {name}";

    // Queries
    ONLY_MATCHING = "Only records that match";
    SORT = "Sort by {by}";
    SORT_BY_DEFAULT = "Sort by {by} when nothing else is asked for";
    LIMIT = "Take at most {number}";
    OFFSET = "Skip the first {number}";
    DISTINCT = "Only one record for each {names}";
    SET_OPTION = "Set the option {name}";

    // What is checked
    CHECK = "Check that {claim}";
    REFUSE_WHEN = "Refuse it when {condition}";
    UNIQUE = "Check that no other record has the same {names}";
    IS_SET = "Check that {names} is set by now";
    NEEDS_TENANT = "Check that there is a tenant";

    // Claims
    HOLDS = "{condition}";
    NOT = "not: {claim}";
    ALL_OF = "{claims}";
    ANY_OF = "{claims}";
    EQUALS = "{name} is {value}";
    DIFFERS = "{name} is not {value}";
    IS_ONE_OF = "{name} is one of {values}";
    IS_GREATER = "{name} is greater than {value}";
    IS_AT_LEAST = "{name} is at least {value}";
    IS_LESS = "{name} is less than {value}";
    IS_AT_MOST = "{name} is at most {value}";
    HAS_VALUE = "{name} has a value";
    HAS_NO_VALUE = "{name} has no value";
    OF_HAVE_VALUES = "{count} of {names} have a value";
    CHANGES = "{name} changes";
    HAS_FORMAT = "{name} matches {pattern}";
    HAS_LENGTH = "{name} has {length}";
    IS_CONFIRMED = "{name} is the same as {other}";
    ACTION_IS = "the action is {names}";
    ONLY_ASKS = "it is only asked what is allowed";

    // When something runs
    HAS_WORKED = "everything before has worked";
    CODE_DECIDES = "the code of the action decides to";
    FUNCTION_DECIDES = "a function decides to";
    CLIENT_CALLS = "a client calls it";
    VALUE_IS_THERE = "there is a value for it";
    NOT_SET_YET = "{name} is not set yet";
    NOTHING_WRONG = "nothing was wrong so far";
    ACTOR_OR_ASKED = "there is an actor, or authorization was asked for";

    // Reads, writes and what else runs
    CREATE_RECORD = "Create {resource}";
    CREATE_OR_UPDATE_RECORD = "Create or update {resource}";
    UPDATE_RECORD = "Update {resource}";
    DESTROY_RECORD = "Destroy {resource}";
    MARK_DESTROYED = "Mark {resource} as destroyed";
    DATABASE_DESTROYS = "The database also deletes each {resource} that refers to it";
    DATABASE_CLEARS = "The database also clears {field} of each {resource} that refers to it";
    READ_RECORD = "Read one {resource}";
    READ_PAGE = "Read a page of {resource}";
    NOTHING_TO_RUN = "There is nothing to run";
    RUN_REACTOR = "Run the reactor {name}";
    REPEAT_REACTOR = "Repeat the reactor {name}";
    TELL_CLIENTS = "Tell clients that listen";
    CALL_NOTIFIER = "Call a notifier";
    PUBLISH = "Publish to {topic}";
    RETURN_NOTHING = "Return nothing, just that it has worked";
    RETURN_NEW = "Return the new {type}";
    RETURN_UPDATED = "Return the updated {type}";
    RETURN = "Return {type}";
    WITHOUT_HIDDEN_FIELDS = "Without the fields that the actor may not see.";

    // Who may do something
    ASK = "Ask {name}";
    NO_POLICY = "Nobody may do this, because no policy is about it";
    SIGNED_IN_MAY = "Whoever is signed in may do this";
    EVERYBODY_MAY = "Everybody may do this";
    NOBODY_MAY = "Nobody may do this";
    ALLOWED_IF = "Allowed if {checks}";
    ALLOWED_UNLESS = "Allowed unless {checks}";
    ALWAYS_ALLOWED_IF = "Always allowed if {checks}";
    ALWAYS_ALLOWED_UNLESS = "Always allowed unless {checks}";
    FORBIDDEN_IF = "Forbidden if {checks}";
    SEVERAL_CHECKS = "Several checks decide";
    ALWAYS = "always";
    NEVER = "never";
    SIGNED_IN = "somebody is signed in";
    NOT_SIGNED_IN = "nobody is signed in";
    IS_ACTOR = "{name} is the actor";
    BECOMES_ACTOR = "{name} becomes the actor";
    ACTOR_CAN_READ = "the actor may read {name}";
    FILTERS_ON = "the filter uses {name}";
    IS_SELECTED = "{name} is selected";
    IS_LOADED = "{name} is loaded";
    COMES_FROM = "it is reached through {name}";
    SIGNAL_RUNS_IT = "the signal {name} runs it";

    // Reactors
    WITH_ACTION = "{what} with {action}";
    RUN_ACTION = "Run {action} of {resource}";
    GET_RECORD = "Get {resource}";
    READ_MANY = "Read many {resource}";
    CREATE_MANY = "Create many {resource}";
    UPDATE_MANY = "Update many {resource}";
    DESTROY_MANY = "Destroy many {resource}";
    WHEN_IT_MATCHES = "when it matches";
    OTHERWISE = "otherwise";

    // Types and what they allow
    LIST_OF = "list of {type}";
    PAGE_OF = "page of {type}";
    KEY_OF = "key of {type}";
    NOTHING = "nothing";
    AT_LEAST = "at least {value}";
    AT_MOST = "at most {value}";
    EXACTLY = "exactly {value}";
    BETWEEN = "between {min} and {max}";
    MORE_THAN = "greater than {value}";
    LESS_THAN = "less than {value}";
    CHARACTER = "{number} character";
    CHARACTERS = "{number} characters";
    ITEM = "{number} item";
    ITEMS = "{number} items";
    BYTES = "{number} bytes";
    MATCHES = "matches {pattern}";
    ONE_OF = "one of {values}";
    KEEPS_SPACES = "spaces around it are kept";
    CAN_BE_EMPTY = "can be empty";
    EACH = "each {constraint}";
    WITH_PARTS = "with {parts}";
    PART = "{name} ({about})";
    OPTIONAL = "optional";

    // Options
    OPTION_DEFAULT = "default";
    OPTION_CONSTRAINTS = "constraints";
    OPTION_IDENTITY = "identity";
    OPTION_BY = "by";
    OPTION_DEFAULT_LIMIT = "default limit";
    OPTION_MAX_PAGE_SIZE = "largest page";
    OPTION_EVENT = "event";
    OPTION_FOR = "for";
    OPTION_ARGUMENT = "argument";
    ALL_OF_ITS_TYPE = "all actions of its type";
    THIS_ACTION = "this action";
    SERIES = "{texts}";
    NOT_SHOWN = "not shown";

    // What functions do. The code is next to these, so they only say what kind of thing it is.
    IF = "If";
    OR_IF = "or if {condition}";
    DEPENDS_ON = "Depending on";
    WHEN_WORKS = "when it works";
    WHEN_FAILS = "when it fails";
    WHEN_SOME = "when there is one";
    WHEN_NONE = "when there is none";
    WHEN_YES = "if so";
    WHEN_NO = "if not";
    FOR_EACH = "For each";
    REPEAT = "Repeat";
    REPEAT_WHILE = "Repeat while";
    COMPUTE = "Work out {name}";
    ALSO_RUNS = "Then";
    GIVE_BACK = "Give back";
    RESULT_IS = "It is";
    GO_ON = "Go on with the next one";
    STOP_REPEATING = "Stop repeating it";
    REFUSE = "Refuse it";
    REFUSE_SAME = "Refuse it with this error";
    FAIL = "Stop with an error";
    CALL = "Call {name}";
    COUNT = "Count {resource}";
    IS_THERE_ONE = "Look whether there is any {resource}";
    CHANGE_SOME = "Change a record";
    READ_SOME = "Read records";

    GIVEN_TO = "given to {name}, which decides whether it runs";
    TRANSACT = "In one transaction, which is undone when something fails";
    LOCAL_FUNCTION = "The function {name}, which only runs when something calls it";
    GIVEN_FUNCTION = "Run the function {name}, which the caller gives";

    FIRST_USE = "The first use of {name} makes it";
    DROPPED = "When {name} is no longer needed";

    // What could not be followed, and why
    UNSEEN = "What happens here is not shown";
    UNSEEN_NOT_FOUND = "The function was not found in the source code.";
    UNSEEN_NO_IMPLEMENTATION = "No implementation of {name} was found in the source code.";
    UNSEEN_SEVERAL = "It can be any of these: {names}.";
    UNSEEN_DEEP = "It is more than {number} calls away from the action.";
    UNSEEN_LONG = "There is more than fits, so everything after this is left out.";
    UNSEEN_MACRO = "It is code that a macro of the application makes.";
    UNSEEN_SQL = "This SQL is only put together when it runs.";
    UNSEEN_VALUE = "Which function this is, is only known when it runs.";
    UNSEEN_ACTION = "Which action this is, is only known when it runs.";
    UNSEEN_CHANGED = "{file} was changed after the program was compiled.";
    UNSEEN_NO_SOURCE = "The source code is not on this machine.";
    UNSEEN_PLACE = "{code} is not shown. {reason}";

    // What a recording has found, and the page does not say
    RECORDED = "Seen when it ran";
    RECORDED_WHY = "This has happened, but nothing above says so.";
    RECORDED_STEP = "Write more than is shown";
    RECORDED_WRITE = "Write into {table}";
    RECORDED_ITSELF = "Nothing above says that the action writes this table.";
    RECORDED_ACTION = "The action {action} has done it, and nothing above says that it runs.";
    RECORDED_DATABASE = "The statement does not name this table: a trigger, a function or a reference of the database has written it.";
    RECORDED_PLACE = "It has written into {table}, which is not shown. {reason}";

    // What functions do with the crates next to Ash
    CACHE_FETCH = "Take it from the cache";
    CACHE_MISS = "when it is not there yet";
    CACHE_FORGET = "Remove it from the cache";
    LIMIT_CHECK = "Check how often this happens";
    ONE_AT_A_TIME = "Only one at a time";
    RUN_LATER = "Run {action} of {resource} later";
    RUN_SOME_LATER = "Run an action later";
    SEND_MESSAGE = "Send a message";
    SEND_LATER = "Send a message later";
    ASK_REMOTE = "Call the other system {name}";

    // What SQL does
    SQL_READ = "Read from {tables}";
    SQL_INSERT = "Insert into {table}";
    SQL_UPDATE = "Change {table}";
    SQL_DELETE = "Delete from {table}";
    SQL_OTHER = "Run an SQL statement";
    SQL_UNCLEAR = "Run an SQL statement that the studio can not read";
    SQL_FIRST = "First make {name}";
    SQL_FROM = "From";
    SQL_JOIN = "Join {table}";
    SQL_LEFT_JOIN = "Join {table}, when there is one";
    SQL_WHERE = "Only where";
    SQL_GROUP = "One result for each";
    SQL_HAVING = "Only results where";
    SQL_SORT = "Sort by";
    SQL_LIMIT = "At most";
    SQL_OFFSET = "Skip the first";
    SQL_TAKE = "Take";
    SQL_SET = "Set";
    SQL_VALUES = "With the values";
    SQL_LOCK = "Lock these rows until the transaction ends";
    SQL_COMBINE = "Combine it with another result";
    SQL_CONFLICT = "When it is there already";
    SQL_CONFLICT_NOTHING = "When it is there already, leave it as it is";
    SQL_RETURNING = "Give back";
    SQL_AT_RUNTIME = "Parts of it are only known when it runs";

    // Mistakes
    NEVER_ATOMIC = "{action} always fails: it has to be atomic, but the identity {identity} is looked up before it, because of `pre_check?`. Use `eager_check?` for the identity, or `require_atomic? false` for the action.";
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page has the English texts from this file, and the compiler says when another language misses one.
    #[test]
    fn the_page_knows_every_phrase() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/web/src/i18n/phrases.json");
        let texts: BTreeMap<String, &str> = EVERY.iter().map(|p| (p.id(), p.english)).collect();
        assert_eq!(texts.len(), EVERY.len());
        let own = serde_json::to_string_pretty(&texts).unwrap() + "\n";
        if std::env::var_os("UPDATE_PHRASES").is_some() {
            std::fs::write(path, &own).unwrap();
        }
        let of_page = std::fs::read_to_string(path).unwrap_or_default();
        assert!(own == of_page, "run this again with UPDATE_PHRASES=1, and translate what is new");
    }
    #[test]
    fn sentences_are_made_of_others() {
        let claim = EQUALS.with([("name", "status".into()), ("value", ":paid".into())]);
        let text = CHECK.with([("claim", claim.into())]);
        assert_eq!(text.to_string(), "Check that status is :paid");
        let json = serde_json::to_value(LOAD.with([("names", all(["a", "b", "c"]))])).unwrap();
        assert_eq!(json["text"], "Load a, b and c");
        assert_eq!(json["values"]["names"]["all"][2], "c");
        assert!(text.is(CHECK) && !text.is(LOAD));
    }
}
