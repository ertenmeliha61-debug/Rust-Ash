//! Notifications of custom transactions.

use super::Notification;
use crate::Result;
use crate::actions::helpers::{
    end_transaction, queue_notifications, start_transaction, take_queued_notifications,
};

/// While it lives, nested actions queue their notifications.
struct Hold {
    outermost: bool,
    /// What was queued by the actions around this one.
    queued_before: Vec<Notification>,
}
impl Hold {
    fn start() -> Self {
        let queued_before = take_queued_notifications();
        Hold { outermost: start_transaction(), queued_before }
    }
}
impl Drop for Hold {
    fn drop(&mut self) {
        let inner = take_queued_notifications();
        queue_notifications(std::mem::take(&mut self.queued_before));
        if !std::thread::panicking() {
            queue_notifications(inner);
        }
        if self.outermost {
            end_transaction();
        }
    }
}

/// Runs a custom transaction (`Ash.transact/3`): sends the notifications of the actions in it
/// after it succeeded, or returns them when `return_notifications` is set. A failure drops them if
/// it `rolls_back`.
pub(crate) fn around_transaction<T>(
    return_notifications: bool,
    rolls_back: bool,
    transaction: impl FnOnce() -> Result<T>,
) -> Result<(T, Vec<Notification>)> {
    let hold = Hold::start();
    match transaction() {
        Err(error) => {
            if rolls_back || return_notifications {
                take_queued_notifications();
            } else if hold.outermost {
                super::notify_and_warn(take_queued_notifications())?;
            }
            Err(error)
        }
        Ok(value) if return_notifications => Ok((value, take_queued_notifications())),
        Ok(value) => {
            if hold.outermost {
                super::notify_and_warn(take_queued_notifications())?;
            }
            Ok((value, vec![]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::helpers::started_transaction;

    fn notification(n: i64) -> Notification {
        Notification { metadata: crate::map! { n: n }, ..Default::default() }
    }
    fn numbers(notifications: Vec<Notification>) -> Vec<i64> {
        let n = |n: Notification| n.metadata.get_atom("n").and_then(|n| n.as_int()).unwrap();
        notifications.into_iter().map(|notification| n(notification) as i64).collect()
    }

    #[test]
    fn notifications_are_returned_or_left_to_the_outermost_transaction() {
        let run = || {
            queue_notifications(vec![notification(1)]);
            Ok(5)
        };
        let (value, notifications) = around_transaction(true, true, run).unwrap();
        assert_eq!((value, numbers(notifications)), (5, vec![1]));

        let ((), notifications) = around_transaction(true, true, || {
            queue_notifications(vec![notification(0)]);
            around_transaction(false, true, run)?;
            let failing: Result<((), _)> = around_transaction(false, true, || {
                queue_notifications(vec![notification(3)]);
                Err("no".into())
            });
            assert!(failing.is_err());
            Ok(())
        })
        .unwrap();
        assert_eq!(numbers(notifications), [0, 1]);

        let ((), notifications) = around_transaction(true, true, || {
            let nothing_to_roll_back: Result<((), _)> = around_transaction(false, false, || {
                queue_notifications(vec![notification(4)]);
                Err("no".into())
            });
            assert!(nothing_to_roll_back.is_err());
            Ok(())
        })
        .unwrap();
        assert_eq!(numbers(notifications), [4]);
        assert!(!started_transaction());
    }

    #[test]
    fn panics_roll_back() {
        let run = || {
            around_transaction(false, true, || -> Result<()> {
                queue_notifications(vec![notification(1)]);
                panic!("oh no")
            })
        };
        assert!(std::panic::catch_unwind(run).is_err());
        assert!(!started_transaction() && take_queued_notifications().is_empty());
    }
}
