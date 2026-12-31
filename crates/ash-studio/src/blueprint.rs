//! What `blueprint.json` contains.
//!
//! `web/src/blueprint.ts` is the contract with the page and explains each field, so there are no comments
//! about them here. Change both together.

use crate::phrases::Text;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Serialize)]
pub(crate) struct Blueprint {
    pub format: u32,
    pub app: App,
    pub domains: Vec<Domain>,
    pub resources: Vec<Resource>,
    pub actions: Vec<Action>,
    pub reactors: Vec<Reactor>,
    pub signals: Vec<Signal>,
    pub problems: Vec<Problem>,
}
#[derive(Debug, Serialize)]
pub(crate) struct Problem {
    pub kind: ProblemKind,
    pub resource: Option<String>,
    pub member: Option<String>,
    pub message: Text,
    pub source: Option<Source>,
    /// Whether nothing but a recording knows it.
    #[serde(skip)]
    pub is_recorded: bool,
}
impl Problem {
    pub fn mistake(resource: Option<String>, message: Text) -> Self {
        let (kind, member, source) = (ProblemKind::Mistake, None, None);
        Problem { kind, resource, member, message, source, is_recorded: false }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProblemKind {
    Mistake,
    /// Logic that the studio could not follow.
    Unseen,
}
#[derive(Debug, Serialize)]
pub(crate) struct App {
    pub name: String,
    pub version: Option<String>,
    pub revision: String,
}
#[derive(Debug, Serialize)]
pub(crate) struct Domain {
    pub id: String,
    pub name: String,
    pub labels: Labels,
    pub description: Option<String>,
    pub resources: Vec<String>,
}
#[derive(Debug, Serialize)]
pub(crate) struct Resource {
    pub id: String,
    pub name: String,
    pub api_name: Option<String>,
    pub domain: Option<String>,
    pub labels: Labels,
    pub description: Option<String>,
    pub data_layer: String,
    pub source: Option<Source>,
    pub fields: Vec<Field>,
    pub relationships: Vec<Relationship>,
    pub states: Vec<StateMachine>,
    pub notes: Vec<Text>,
}
#[derive(Debug, Serialize)]
pub(crate) struct StateMachine {
    pub field: String,
    pub states: Vec<State>,
    pub transitions: Vec<Transition>,
}
#[derive(Debug, Serialize)]
pub(crate) struct State {
    pub name: String,
    pub labels: Labels,
    pub initial: bool,
}
#[derive(Debug, Serialize)]
pub(crate) struct Transition {
    pub action: String,
    pub from: Vec<String>,
    pub to: Vec<String>,
}
#[derive(Debug, Serialize)]
pub(crate) struct Field {
    pub name: String,
    pub kind: &'static str,
    #[serde(rename = "type")]
    pub type_: Text,
    pub public: bool,
    pub primary_key: bool,
    pub optional: bool,
    pub sensitive: bool,
    pub default: Option<String>,
    pub constraints: Vec<Text>,
    pub expression: Option<String>,
    pub logic: Vec<Node>,
    pub unseen: usize,
    pub labels: Labels,
    pub description: Option<String>,
}
#[derive(Debug, Serialize)]
pub(crate) struct Relationship {
    pub name: String,
    #[serde(rename = "type")]
    pub type_: &'static str,
    pub destination: String,
    pub through: Option<String>,
    pub on: Option<String>,
    pub public: bool,
    pub labels: Labels,
    pub description: Option<String>,
}
#[derive(Debug, Serialize)]
pub(crate) struct Action {
    pub id: String,
    pub resource: String,
    pub name: String,
    #[serde(rename = "type")]
    pub type_: &'static str,
    pub primary: bool,
    pub labels: Labels,
    pub description: Option<String>,
    pub source: Option<Source>,
    pub entries: Vec<Entry>,
    pub triggers: Vec<Trigger>,
    pub inputs: Vec<Input>,
    pub parameters: Vec<&'static str>,
    pub output: Output,
    pub typescript: Option<String>,
    pub stages: Vec<Stage>,
    pub unseen: usize,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Entry {
    pub protocol: &'static str,
    pub method: String,
    pub target: String,
    pub path: Option<String>,
}
#[derive(Debug, Serialize)]
pub(crate) struct Trigger {
    pub kind: &'static str,
    pub name: String,
    pub title: Text,
    pub code: Option<String>,
    pub timezone: Option<String>,
    pub condition: Option<String>,
    pub notes: Vec<Text>,
}
#[derive(Debug, Serialize)]
pub(crate) struct Input {
    pub name: String,
    #[serde(rename = "type")]
    pub type_: Text,
    pub from: &'static str,
    pub required: bool,
    pub sensitive: bool,
    pub default: Option<String>,
    pub constraints: Vec<Text>,
    pub labels: Labels,
    pub description: Option<String>,
    pub parts: Vec<Part>,
}
#[derive(Debug, Serialize)]
pub(crate) struct Part {
    pub name: String,
    #[serde(rename = "type")]
    pub type_: Text,
    pub required: bool,
    pub constraints: Vec<Text>,
    pub labels: Labels,
    pub description: Option<String>,
    pub parts: Vec<Part>,
}
#[derive(Debug, Serialize)]
pub(crate) struct Output {
    pub kind: &'static str,
    #[serde(rename = "type")]
    pub type_: Text,
    pub resource: Option<String>,
    pub status: Option<u16>,
    pub fields: Vec<Returned>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Returned {
    pub name: String,
    pub kind: &'static str,
    #[serde(rename = "type")]
    pub type_: Text,
    pub nullable: bool,
    pub always: bool,
    pub labels: Labels,
    pub description: Option<String>,
    pub parts: Vec<Part>,
}
/// Names for people, by language.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(transparent)]
pub(crate) struct Labels(BTreeMap<String, String>);
impl Labels {
    pub fn of(name: &str, labels: &ash::Labels) -> Self {
        labels.or_usual(name).into()
    }
}
impl From<ash::Labels> for Labels {
    fn from(labels: ash::Labels) -> Self {
        Labels(labels.iter().map(|(name, text)| (name.to_owned(), text.to_owned())).collect())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StageKind {
    First,
    Input,
    Logic,
    Authorize,
    Before,
    Run,
    After,
    Notify,
    Result,
    Recorded,
}
#[derive(Debug, Serialize)]
pub(crate) struct Stage {
    pub id: String,
    pub kind: StageKind,
    pub title: Text,
    pub summary: Option<Text>,
    pub steps: Vec<Step>,
    pub in_transaction: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StepKind {
    Cast,
    Validation,
    Change,
    Preparation,
    Filter,
    Policy,
    Hook,
    Read,
    Write,
    Function,
    Reactor,
    Signal,
    Publish,
    Return,
    /// What an extension adds. The document only has the kind of the feature.
    #[serde(untagged)]
    Feature(&'static str),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Origin {
    Action,
    Pipeline,
    Resource,
    Domain,
    Extension,
    Framework,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Step {
    pub id: String,
    pub kind: StepKind,
    pub title: Text,
    pub detail: Option<String>,
    pub description: Option<Text>,
    pub notes: Vec<Text>,
    pub origin: Origin,
    pub conditions: Vec<Text>,
    pub cases: Vec<Case>,
    pub policy: Option<Policy>,
    pub failure: Option<Failure>,
    pub options: Vec<Opt>,
    pub links: Vec<Link>,
    pub source: Option<Source>,
    pub logic: Vec<Node>,
    /// The type of the application that does it.
    #[serde(skip)]
    pub type_name: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Case {
    pub when: Text,
    pub then: Text,
}
/// Something that a function or an SQL statement does.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub title: Text,
    pub code: Option<String>,
    pub note: Option<Text>,
    pub failure: Option<Failure>,
    pub links: Vec<Link>,
    pub source: Option<Source>,
    pub branches: Vec<NodeBranch>,
    /// Whether it is a line of code that does something outside of the program.
    #[serde(skip)]
    pub has_effect: bool,
    /// The tables that a statement writes, as it calls them.
    #[serde(skip)]
    pub writes: Vec<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NodeKind {
    Condition,
    Choice,
    Loop,
    Read,
    Write,
    Call,
    Hook,
    Set,
    Compute,
    Fail,
    Return,
    Sql,
    Cache,
    Limit,
    Lock,
    Job,
    Mail,
    Remote,
    /// A part of an SQL statement.
    Clause,
    /// Something that could not be followed. The note says why.
    Unseen,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct NodeBranch {
    pub label: Option<Text>,
    pub nodes: Vec<Node>,
}
impl Node {
    pub fn new(kind: NodeKind, title: impl Into<Text>) -> Self {
        Node {
            id: String::new(),
            kind,
            title: title.into(),
            code: None,
            note: None,
            failure: None,
            links: vec![],
            source: None,
            branches: vec![],
            has_effect: false,
            writes: vec![],
        }
    }
    pub fn code(self, code: impl Into<String>) -> Self {
        let code = code.into();
        Node { code: Some(code).filter(|code| !code.is_empty()), ..self }
    }
    /// What is inside of it, unless that is nothing.
    pub fn inside(mut self, label: Option<Text>, nodes: Vec<Node>) -> Self {
        if !nodes.is_empty() || label.is_some() {
            self.branches.push(NodeBranch { label, nodes });
        }
        self
    }
}
impl Step {
    /// A step that Ash does on its own. The id is set when it is known where the step is.
    pub fn new(kind: StepKind, title: impl Into<Text>) -> Self {
        Step {
            id: String::new(),
            kind,
            title: title.into(),
            detail: None,
            description: None,
            notes: vec![],
            origin: Origin::Framework,
            conditions: vec![],
            cases: vec![],
            policy: None,
            failure: None,
            options: vec![],
            links: vec![],
            source: None,
            logic: vec![],
            type_name: None,
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Policy {
    pub bypass: bool,
    pub checks: Vec<Check>,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Check {
    pub effect: &'static str,
    pub text: Text,
    pub filters: bool,
    #[serde(skip)]
    pub type_name: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Failure {
    pub status: u16,
    pub code: &'static str,
    pub message: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Opt {
    pub name: Text,
    pub value: Text,
}
impl Opt {
    pub fn new(name: impl Into<Text>, value: impl Into<Text>) -> Self {
        Opt { name: name.into(), value: value.into() }
    }
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Link {
    pub kind: LinkKind,
    pub id: String,
    pub label: LinkLabel,
}
#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum LinkLabel {
    /// One of those that the page knows.
    Known(&'static str),
    Said(Text),
}
impl From<&'static str> for LinkLabel {
    fn from(name: &'static str) -> Self {
        LinkLabel::Known(name)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LinkKind {
    Action,
    Resource,
    Reactor,
    Signal,
}
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Source {
    pub file: String,
    pub line: u32,
    pub code: Option<String>,
}
impl From<ash::Location> for Source {
    fn from(location: ash::Location) -> Self {
        let ash::Location { file, line, code } = location;
        Source { file: file.to_owned(), line, code: code.map(str::to_owned) }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Reactor {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub inputs: Vec<ReactorInput>,
    pub steps: Vec<ReactorStep>,
    pub returns: Option<String>,
}
#[derive(Debug, Serialize)]
pub(crate) struct ReactorInput {
    pub name: String,
    pub default: Option<String>,
    pub description: Option<String>,
}
#[derive(Debug, Serialize)]
pub(crate) struct ReactorStep {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub title: Text,
    pub description: Option<String>,
    pub after: Vec<String>,
    pub arguments: Vec<ReactorArgument>,
    pub max_retries: Option<usize>,
    pub undo: bool,
    pub compensate: bool,
    pub conditional: bool,
    pub links: Vec<Link>,
    pub source: Option<Source>,
    pub logic: Vec<Node>,
    pub branches: Vec<Branch>,
}
#[derive(Debug, Serialize)]
pub(crate) struct ReactorArgument {
    pub name: String,
    pub from: &'static str,
    pub text: String,
}
#[derive(Debug, Serialize)]
pub(crate) struct Branch {
    pub label: Option<Text>,
    pub steps: Vec<ReactorStep>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Signal {
    pub id: String,
    pub name: String,
    pub group: String,
    pub phase: &'static str,
    pub description: Option<String>,
    pub arguments: Vec<SignalArgument>,
    pub emitted_by: Vec<String>,
    pub heard_by: Vec<Listener>,
}
#[derive(Debug, Serialize)]
pub(crate) struct SignalArgument {
    pub name: String,
    #[serde(rename = "type")]
    pub type_: Text,
    pub required: bool,
}
#[derive(Debug, Serialize)]
pub(crate) struct Listener {
    pub listener: String,
    pub action: String,
}
