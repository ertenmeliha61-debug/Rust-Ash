//! Notifications of the steps of a reactor (`Ash.Reactor.Notifications`).

use super::{Context, Middleware, ReactorError, Result, StepError};
use crate::Value;
use crate::actions::helpers::{queue_notifications, started_transaction};
use crate::notifier::Notification;
use parking_lot::Mutex;
use std::sync::Arc;

/// Collects notifications while the steps of a reactor run, and sends them when it is complete.
/// When it fails they are dropped. Reactors made with [`super::builder`] have this middleware.
#[derive(Clone, Copy, Debug, Default)]
pub struct Notifications;

/// The notifications of the running reactors, the innermost one last.
#[derive(Clone, Default)]
struct Collectors(Vec<Arc<Mutex<Vec<Notification>>>>);
/// What was collected before the reactor halted.
struct Halted(Mutex<Vec<Notification>>);

impl Collectors {
    fn of(context: &Context) -> Self {
        context.data::<Collectors>().cloned().unwrap_or_default()
    }
}
impl Middleware<Value> for Notifications {
    fn init(&self, mut context: Context) -> Result<Context, StepError> {
        let mut collectors = Collectors::of(&context);
        let halted = context.data::<Halted>().map(|halted| std::mem::take(&mut *halted.0.lock()));
        collectors.0.push(Arc::new(Mutex::new(halted.unwrap_or_default())));
        context.remove_data::<Halted>();
        context.insert_data(collectors);
        Ok(context)
    }
    fn halt(&self, mut context: Context) -> Result<Context, StepError> {
        let mut collectors = Collectors::of(&context);
        if let Some(collected) = collectors.0.pop() {
            context.insert_data(Halted(Mutex::new(std::mem::take(&mut *collected.lock()))));
        }
        context.insert_data(collectors);
        Ok(context)
    }
    fn complete(&self, result: Value, context: &Context) -> Result<Value, StepError> {
        let mut collectors = Collectors::of(context).0;
        let Some(own) = collectors.pop() else {
            return Ok(result);
        };
        let notifications = std::mem::take(&mut *own.lock());
        if let Some(outer) = collectors.pop() {
            outer.lock().extend(notifications);
            return Ok(result);
        }
        let unsent = crate::notifier::notify(notifications);
        if started_transaction() {
            queue_notifications(unsent);
        } else if !unsent.is_empty() {
            crate::config::log(
                crate::config::LogLevel::Warn,
                &format!(
                    "Missed {} notifications in Reactor complete hook.\n\n\
                     This happens when your steps return notifications but they are unable to be \
                     published\nupon successful completion of the reactor.\n",
                    unsent.len()
                ),
            );
        }
        Ok(result)
    }
    fn error(&self, _error: &ReactorError, context: &Context) -> Option<ReactorError> {
        if let Some(own) = Collectors::of(context).0.pop() {
            own.lock().clear();
        }
        None
    }
}

/// Sends notifications when the reactor is complete. Without the [`Notifications`] middleware they
/// are sent immediately.
pub fn enqueue_notifications(context: &Context, notifications: Vec<Notification>) -> Result<()> {
    match Collectors::of(context).0.last() {
        Some(collector) => {
            collector.lock().extend(notifications);
            Ok(())
        }
        None => crate::notifier::notify_and_warn(notifications),
    }
}
