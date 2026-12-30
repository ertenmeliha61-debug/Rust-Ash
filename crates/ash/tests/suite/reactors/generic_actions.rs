//! Steps that run generic actions, and generic actions that run reactors.

use super::*;
use crate::support::{see, seen};

resource! {
    Wooter, domain: ReactorsDomain;
    actions {
        action :celebrate, :string {
            argument :excitement_level, :integer, default: 3, allow_nil?: false
            run |input, _context| {
                assert_eq!(input.context.get_atom("wat"), Some(&17.into()));
                let level = input.get_argument("excitement_level").as_int().unwrap();
                Ok(format!("W{}t", "o".repeat(level as usize)))
            }
        }
        action :undo_celebrate {
            argument :result_to_undo, :string
            argument :input_to_undo, :map
            run |input, _context| {
                let level = input.get_argument("input_to_undo").field("excitement_level");
                see(format!("undo {} {level}", input.get_argument("result_to_undo")));
                Ok(())
            }
        }
        action :whoami, :string { primary? true  run |_input, context| Ok(context.actor()) }
    }
}
reactor! {
    Celebrate;
    input :excitement_level
    action :celebrate, Wooter, :celebrate {
        inputs %{excitement_level: input(:excitement_level)}
        context value(%{wat: 17})
    }
}
reactor! {
    CelebrateALot;
    input :excitement_level
    action :celebrate, Wooter, :celebrate {
        inputs %{excitement_level: input(:excitement_level)}
        where |arguments| arguments["input"].field("excitement_level") > 3.into()
        context %{wat: 17}
    }
}
reactor! {
    CelebrateTooEarly;
    action :celebrate, Wooter, :celebrate {
        inputs excitement_level: value(1)
        context %{wat: 17}
        undo :always
        undo_action :undo_celebrate
    }
    action :who, Wooter { wait_for :celebrate }
    flunk :fail, "hell, {who}!" { argument :who, result(:who) }
}
#[test]
fn runs_a_generic_action() {
    assert_eq!(run!(Celebrate { excitement_level: 7 }).unwrap(), "Wooooooot".into());
    assert_eq!(run!(CelebrateALot { excitement_level: 7 }).unwrap(), "Wooooooot".into());
    assert_eq!(run!(CelebrateALot { excitement_level: 2 }).unwrap(), Value::Nil);
    let error = CelebrateTooEarly::run_with((), opts! { actor: "Biff" }, &Options::sync());
    assert_error(error, "hell, Biff!");
    assert_eq!(seen(), ["undo Wot 1"]);
}

reactor! {
    Echo;
    input :input
    step :echo { argument :echo, input(:input)  run |arguments| Ok(arguments["echo"].clone()) }
}
reactor! {
    EchoWithOptionalInput;
    input :input
    input :something_else
    input :punctuation { default "" }
    template :echo {
        argument :echo, input(:input)
        argument :punctuation, input(:punctuation)
        template "{echo}{punctuation}"
    }
}
reactor! {
    Failing;
    input :input
    step :fail {
        argument :input, input(:input)
        run || Err::<(), _>("reactor step failed".into())
    }
}
reactor! {
    /// Uses the resource whose action runs it.
    CallsBack;
    action :echo, EchoResource, :echo { inputs input: value("Doc") }
}
fn same_thread(here: std::thread::ThreadId) -> bool {
    std::thread::current().id() == here
}
reactor! {
    Threads;
    input :here
    map :both {
        source value([1, 2])
        allow_async? true
        step :same {
            argument :here, input(:here)
            run |arguments| {
                let Value::Opaque(here) = &arguments["here"] else { return Ok(false) };
                Ok(same_thread(*here.downcast_ref::<std::thread::ThreadId>().unwrap()))
            }
        }
    }
}
resource! {
    EchoResource, domain: ReactorsDomain;
    actions {
        action :echo, :string { argument :input, :string, allow_nil?: false  run Echo }
        action :echo2, :string {
            argument :input, :string, allow_nil?: false
            argument :something_else, :string
            run EchoWithOptionalInput
        }
        action :echo_explicit, :string {
            argument :input, :string, allow_nil?: false
            run reactor(Echo)
        }
        action :echo_with_options, :string {
            argument :input, :string, allow_nil?: false
            transaction? true
            run reactor(Echo, async?: false, max_concurrency: 4, timeout: 1_000)
        }
        action :echo_without_result { argument :input, :string  run reactor(Echo) }
        action :fail, :string { argument :input, :string, allow_nil?: false  run Failing }
        action :call_back, :string { run CallsBack }
        action :threads, {:array, :boolean} {
            argument :here, :term
            run reactor(Threads, async?: false)
        }
    }
    code_interface {
        define :echo, args: [:input]
        define :echo2, args: [:input]
        define :echo_explicit, args: [:input]
        define :echo_with_options, args: [:input]
        define :echo_without_result, args: [:input]
        define :fail, args: [:input]
        define :call_back
        define :threads, args: [:here]
    }
}
resource! {
    MissingInput, domain: ReactorsDomain;
    actions {
        action :echo, :string { run reactor(EchoWithOptionalInput) }
        action :broken { run reactor(Broken) }
    }
}
reactor! {
    Broken;
    read :posts, ReactorsPost, :missing
}
#[test]
fn reactors_can_be_actions() {
    EchoResource::resource().verify().unwrap();
    assert_eq!(EchoResource::echo("Marty", (), ()).unwrap(), "Marty".into());
    // Inputs without an argument value are `nil`, or have their default.
    assert_eq!(EchoResource::echo2("Marty", (), ()).unwrap(), "Marty".into());
    assert_eq!(EchoResource::echo_explicit("Marty", (), ()).unwrap(), "Marty".into());
    assert_eq!(EchoResource::echo_with_options("Marty", (), ()).unwrap(), "Marty".into());
    assert_eq!(EchoResource::echo_without_result("Marty", (), ()).unwrap(), Value::Nil);
    assert_eq!(EchoResource::call_back((), ()).unwrap(), "Doc".into());
    let here = Value::opaque(std::thread::current().id());
    assert_eq!(EchoResource::threads(here, (), ()).unwrap(), list![true, true]);
}
#[test]
fn errors_of_reactors_are_unwrapped() {
    let error = assert_error(EchoResource::fail("test", (), ()), "reactor step failed");
    assert_eq!(error.errors().len(), 1);
    assert!(!error.errors()[0].is_class());
}
#[test]
fn resources_check_their_reactors() {
    let error = MissingInput::resource().verify().unwrap_err().to_string();
    let missing = "arguments for all the Reactor's inputs.  Missing `:input`, `:something_else`";
    assert!(error.contains(missing), "{error}");
    assert!(error.contains("refers to an action named `missing` which doesn't exist"), "{error}");
}
