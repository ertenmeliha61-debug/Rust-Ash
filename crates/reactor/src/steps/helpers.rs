use super::step_options;
use crate::name::Part;
use crate::{
    Argument, Arguments, Context, ForcedFailure, IntoSteps, Key, Name, Outcome, Source, Step,
    StepError, StepImpl, Template, Value,
};

/// Returns one of the arguments.
pub(super) struct ReturnArgument(pub(super) &'static str);
impl<V: Value> StepImpl<V> for ReturnArgument {
    fn run(&self, arguments: &Arguments<V>, _: &Context<V>) -> Result<Outcome<V>, StepError> {
        let value = arguments.get(self.0).ok_or("Unable to find argument")?;
        Ok(Outcome::done(value.clone()))
    }
    fn describe(&self) -> String {
        "Reactor.Step.ReturnArgument".into()
    }
}
/// Returns all arguments as one value.
struct ReturnAllArguments;
impl<V: Value> StepImpl<V> for ReturnAllArguments {
    fn run(&self, arguments: &Arguments<V>, _: &Context<V>) -> Result<Outcome<V>, StepError> {
        Ok(Outcome::done(arguments.to_value()))
    }
    fn describe(&self) -> String {
        "Reactor.Step.ReturnAllArguments".into()
    }
}

/// A step whose result has a field for each of its arguments.
pub fn collect<V: Value>(name: impl Into<Name>) -> Step<V> {
    Step::with_impl(name, ReturnAllArguments).max_retries(1)
}

/// A step that describes its arguments and context, for example to print them. Its result is nil.
pub fn debug<V: Value>(
    name: impl Into<Name>,
    write: impl Fn(&str) + Send + Sync + 'static,
) -> Step<V> {
    Step::with_impl(name, Debug(write)).max_retries(0)
}
struct Debug<F>(F);
impl<V: Value, F: Fn(&str) + Send + Sync + 'static> StepImpl<V> for Debug<F> {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        let step = context.current_step.as_ref().map(Name::inspect).unwrap_or_default();
        let mut values: Vec<_> =
            context.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
        values.sort_by(|(a, _), (b, _)| a.cmp(b));
        (self.0)(&format!(
            "# Debug information for step `{step}`.\n\n## Arguments\n\n```\n{}\n```\n\n\
             ## Context\n```\n{}\n```\n",
            arguments.to_value().inspect(),
            V::from_fields(values).inspect()
        ));
        Ok(Outcome::done(V::nil()))
    }
    fn describe(&self) -> String {
        "Reactor.Step.Debug".into()
    }
}

/// A step that fills its arguments into a text. The result is made from the text with `V::from`.
///
/// ```
/// use reactor::{AnyValue, TextTemplate, input, template};
///
/// let greeting = template::<AnyValue>("greeting", "Hello {name}!", AnyValue::new)
///     .argument("name", input("name"));
/// ```
pub fn template<V: Value>(
    name: impl Into<Name>,
    text: impl Into<TextTemplate>,
    make: impl Fn(String) -> V + Send + Sync + 'static,
) -> Step<V> {
    Step::with_impl(name, Fill { text: text.into(), make }).max_retries(1)
}
struct Fill<F> {
    text: TextTemplate,
    make: F,
}
impl<V: Value, F: Fn(String) -> V + Send + Sync + 'static> StepImpl<V> for Fill<F> {
    fn run(&self, arguments: &Arguments<V>, _: &Context<V>) -> Result<Outcome<V>, StepError> {
        Ok(Outcome::done((self.make)(self.text.fill(arguments)?)))
    }
    fn describe(&self) -> String {
        "Reactor.Step.Template".into()
    }
}

/// Makes the reactor fail. See [`flunk`].
pub struct Flunk<V> {
    step: Step<V>,
    message: Message<V>,
}
enum Message<V> {
    Text(TextTemplate),
    Argument(Argument<V>),
}
/// A step that always fails with a message, which can contain arguments like a [`TextTemplate`]. The
/// error is a [`ForcedFailure`] with the arguments.
///
/// Another step, named `{:name, :arguments}`, collects the arguments first. Guards see them as the
/// argument `arguments`.
pub fn flunk<V: Value>(name: impl Into<Name>, message: impl Into<TextTemplate>) -> Flunk<V> {
    Flunk { step: super::unfinished(name), message: Message::Text(message.into()) }
}
step_options!(Flunk);
impl<V: Value> Flunk<V> {
    /// Takes the message from an argument in place of a text. Its name does not matter.
    pub fn message(mut self, message: Argument<V>) -> Self {
        self.message = Message::Argument(Argument { name: MESSAGE.into(), ..message });
        self
    }
}
const MESSAGE: &str = "message";
const ARGUMENTS: &str = "arguments";
struct Fail(Option<TextTemplate>);
impl<V: Value> StepImpl<V> for Fail {
    fn run(&self, arguments: &Arguments<V>, context: &Context<V>) -> Result<Outcome<V>, StepError> {
        let given = arguments.value(ARGUMENTS).fields().unwrap_or_default();
        let given: Arguments<V> = given.into_iter().collect();
        let message = match &self.0 {
            Some(text) => text.fill(&given)?,
            None => arguments.value(MESSAGE).to_text(),
        };
        let step = context.current_step.clone().unwrap_or_else(|| "flunk".into());
        Err(StepError::new(ForcedFailure { step, message, arguments: given }))
    }
    fn describe(&self) -> String {
        "Reactor.Step.Fail".into()
    }
}
impl<V: Value> IntoSteps<V> for Flunk<V> {
    fn into_steps(self) -> Result<Vec<Step<V>>, StepError> {
        let Flunk { mut step, message } = self;
        let name = Name::composite([Part::from(&step.name), Part::from(ARGUMENTS)]);
        let mut arguments = collect(name.clone());
        arguments.arguments = std::mem::take(&mut step.arguments);
        arguments.wait_for = std::mem::take(&mut step.wait_for);
        step = step.argument(ARGUMENTS, Template::new(Source::Result(name)));
        let text = match message {
            Message::Text(text) => Some(text),
            Message::Argument(message) => {
                step.arguments.push(message);
                None
            }
        };
        step.implementation = std::sync::Arc::new(Fail(text));
        Ok(vec![arguments, step])
    }
}

/// A text with placeholders for arguments, such as `Hello {user.name}`. Braces are written `{{` and
/// `}}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextTemplate(Vec<Piece>);
#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Argument(Name, Vec<Key>),
}
impl From<&str> for TextTemplate {
    fn from(text: &str) -> Self {
        let mut parts = vec![];
        let mut literal = String::new();
        let mut chars = text.chars().peekable();
        while let Some(char) = chars.next() {
            match char {
                '{' | '}' if chars.peek() == Some(&char) => {
                    chars.next();
                    literal.push(char);
                }
                '{' => {
                    let placeholder: String = chars.by_ref().take_while(|c| *c != '}').collect();
                    let mut segments = placeholder.trim().split('.');
                    let argument = Name::from(segments.next().unwrap_or_default());
                    let path = segments.map(|segment| match segment.parse::<usize>() {
                        Ok(index) => Key::Index(index),
                        Err(_) => Key::from(segment),
                    });
                    if !literal.is_empty() {
                        parts.push(Piece::Text(std::mem::take(&mut literal)));
                    }
                    parts.push(Piece::Argument(argument, path.collect()));
                }
                _ => literal.push(char),
            }
        }
        if !literal.is_empty() {
            parts.push(Piece::Text(literal));
        }
        TextTemplate(parts)
    }
}
impl From<String> for TextTemplate {
    fn from(text: String) -> Self {
        TextTemplate::from(text.as_str())
    }
}
impl TextTemplate {
    /// Replaces the placeholders. Fails when there is no argument with the name of one.
    pub fn fill<V: Value>(&self, arguments: &Arguments<V>) -> Result<String, StepError> {
        let mut out = String::new();
        for part in &self.0 {
            match part {
                Piece::Text(text) => out.push_str(text),
                Piece::Argument(name, path) => {
                    let value = arguments
                        .get(name.as_str())
                        .cloned()
                        .ok_or_else(|| format!("the template uses an unknown argument `{name}`"))?;
                    let value = path.iter().try_fold(value, |value, key| value.get(key));
                    out.push_str(&value.map(|value| value.to_text()).unwrap_or_default());
                }
            }
        }
        Ok(out)
    }
}
