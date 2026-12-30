//! Running of the hooks of a generic action.

use super::*;
use crate::changeset::SpanInfo;
use crate::notifier::Notification;
use crate::tracer::SpanType;

impl ActionInput {
    /// Runs the before action hooks, until one of them makes the input invalid. Returns the
    /// notifications of the hooks.
    pub(crate) fn run_before_actions(mut self) -> Result<(ActionInput, Vec<Notification>)> {
        if self.before_action.is_empty() || !self.valid {
            return Ok((self, vec![]));
        }
        let hooks = self.before_action.clone();
        let span = SpanInfo::of((&self).into());
        self.phase = InputPhase::BeforeAction;
        let mut input = self;
        let mut notifications = vec![];
        for hook in hooks {
            let mut result = span.hook(SpanType::BeforeAction, "before_action", || hook(input));
            input = result.subject;
            notifications.append(&mut result.notifications);
            if let Some(error) = input.to_error() {
                return Err(error);
            }
        }
        Ok((input, notifications))
    }

    /// Runs the after action hooks. Returns the result with all notifications.
    pub(crate) fn run_after_actions(
        mut self,
        mut result: Value,
        mut notifications: Vec<Notification>,
    ) -> Result<(Value, ActionInput, Vec<Notification>)> {
        self.phase = InputPhase::AfterAction;
        let span = SpanInfo::of((&self).into());
        for hook in &self.after_action {
            let returned =
                span.hook(SpanType::AfterAction, "after_action", || hook(&self, result))?;
            result = returned.value;
            if returned.notifications.is_empty() {
                continue;
            }
            notifications.extend(returned.notifications);
            for notification in &mut notifications {
                notification.resource.get_or_insert(self.resource);
                if notification.action.is_none() {
                    notification.action = self.action.clone();
                }
                if notification.data.is_none() {
                    notification.data = result.as_record().cloned();
                }
                if notification.actor.is_none() {
                    notification.actor = self.private.actor.clone();
                }
            }
        }
        Ok((result, self, notifications))
    }

    /// Runs the before transaction hooks, until one of them makes the input invalid. The action does
    /// not run then.
    pub(crate) fn run_before_transactions(self) -> Result<ActionInput> {
        let hooks = self.before_transaction.clone();
        let span = SpanInfo::of((&self).into());
        let mut input = self;
        for hook in hooks {
            input = span.hook(SpanType::BeforeTransaction, "before_transaction", || hook(input))?;
            if !input.valid {
                break;
            }
        }
        match input.to_error() {
            Some(error) => Err(error),
            None => Ok(input),
        }
    }

    /// Runs the after transaction hooks, each with the result of the previous one.
    pub(crate) fn run_after_transactions(&self, result: Result<Value>) -> Result<Value> {
        if self.after_transaction.is_empty() {
            return result;
        }
        let span = SpanInfo::of(self.into());
        let input = ActionInput { phase: InputPhase::AfterTransaction, ..self.clone() };
        let result = input.after_transaction.iter().fold(result, |result, hook| {
            span.hook(SpanType::AfterTransaction, "after_transaction", || hook(&input, result))
        });
        // A hook can not make up for an error that ends a transaction around the action.
        match crate::process::rollback_error(self.resource) {
            Some(error) => result.and(Err(error)),
            None => result,
        }
    }

    /// Runs `inner` inside of the around transaction hooks.
    pub(crate) fn run_around_transactions(
        mut self,
        inner: &mut dyn FnMut(ActionInput) -> Result<Value>,
    ) -> Result<Value> {
        if self.around_transaction.is_empty() {
            return inner(self);
        }
        let around = self.around_transaction.remove(0);
        around(self, &mut |input| input.run_around_transactions(inner))
    }
}
