//! Upgrading the update of a record to an atomic update query, which does not depend on the
//! original data still being current.

use super::strategy::{Request, primary_key_filter};
use crate::actions::helpers;
use crate::actions::writing::Written;
use crate::bulk::BulkStatus;
use crate::data_layer::{Feature, can};
use crate::error::to_error_class_for;
use crate::opts::BulkTransaction;
use crate::resource::{Action, ActionType, AuthorizeWith, BulkStrategy};
use crate::types::Atomic;
use crate::{AshError, Changeset, ErrorKind, Map, Opts, Query, Result, Value, map};
use std::sync::Arc;

/// Whether an update can run atomically, or why not.
pub(super) enum Upgrade {
    Atomic(Box<Upgraded>),
    NotAtomic(String),
}
pub(super) struct Upgraded {
    changeset: Changeset,
    params: Map,
    read_action: Arc<Action>,
}

pub(super) fn to_atomic(
    changeset: &Changeset,
    action: &Arc<Action>,
    opts: &Opts,
) -> Result<Upgrade> {
    let resource = changeset.resource;
    let not_atomic = |reason: &str| Ok(Upgrade::NotAtomic(reason.to_owned()));
    let read_action = match action.atomic_upgrade_with {
        None => resource.primary_action(ActionType::Read),
        Some(name) => Some(resource.action(name).ok_or_else(|| {
            AshError::framework(format!(
                "{resource:?}.atomic_upgrade_with is set to {name}, which is not a valid action"
            ))
        })?),
    };
    let dirty: Vec<&str> = changeset
        .dirty_hooks
        .iter()
        .copied()
        .filter(|hook| !matches!(*hook, "after_action" | "after_transaction"))
        .collect();
    if !action.require_atomic && !action.atomic_upgrade {
        return not_atomic("action has `atomic_upgrade? false`");
    }
    if !can(resource, Feature::ExprError) && opts.authorize == Some(true) {
        return not_atomic("data layer does not support adding errors to a query");
    }
    if !can(resource, Feature::UpdateQuery) {
        return not_atomic("data layer does not support updating a query");
    }
    if dirty.contains(&"manage_relationships") {
        return not_atomic("cannot atomically manage relationships");
    }
    if !dirty.is_empty() {
        let phases = Value::list(dirty.iter().map(|hook| Value::atom(*hook)));
        return Ok(Upgrade::NotAtomic(format!(
            "cannot atomically run a changeset with hooks in any phase other than `after_action` or `after_transaction`, got hooks in phases {phases:?}"
        )));
    }
    let Some(read_action) = read_action.cloned() else {
        return not_atomic(
            "cannot atomically update a record without a primary read action or a configured `atomic_upgrade_with` action",
        );
    };
    if opts.atomic_upgrade == Some(false) {
        return not_atomic("atomic upgrade was disabled with opts");
    }
    Ok(match changeset.atomic_upgrade(action, opts)? {
        Atomic::Atomic((changeset, params)) => {
            Upgrade::Atomic(Box::new(Upgraded { changeset, params, read_action }))
        }
        Atomic::NotAtomic(reason) => Upgrade::NotAtomic(reason),
    })
}

impl Upgraded {
    pub(super) fn run(
        self,
        original: Changeset,
        action: &Arc<Action>,
        opts: Opts,
    ) -> Result<Written> {
        let Upgraded { mut changeset, params, read_action } = self;
        let resource = changeset.resource;
        changeset.data = original.data.clone();
        let domain = original.domain.or(changeset.domain);
        let (changeset, opts) = helpers::set_context_and_get_opts(domain, changeset, opts)?;
        let changeset = helpers::apply_opts_load(changeset, &opts);
        let domain = super::required_domain(&changeset)?;
        let Some(data) = original.data_record() else {
            return Err(AshError::framework("a single update needs the record that it updates"));
        };

        let mut query = Query::new(resource);
        query.private.internal = true;
        let mut read_opts = Opts::new().authorize(false).context(changeset.context.clone());
        read_opts.actor = opts.actor.clone();
        read_opts.tenant = changeset.tenant.clone();
        read_opts.tracer = opts.tracer.clone();
        let query = query
            .for_read(read_action.name, map! {}, read_opts)
            .filter(primary_key_filter(resource, std::slice::from_ref(data)));
        let query = helpers::unscope_write_read_as_of(query, changeset.as_of.as_ref());

        let return_notifications = Opts::is_true(opts.return_notifications);
        let transaction = if action.transaction == Some(false) {
            BulkTransaction::None
        } else {
            BulkTransaction::Batch
        };
        let opts = Opts {
            strategy: Some(vec![BulkStrategy::Atomic, BulkStrategy::Stream]),
            read_action: Some(read_action.name),
            tenant: changeset.tenant.clone(),
            authorize_query: Some(false),
            authorize_changeset_with: Some(if can(resource, Feature::ExprError) {
                AuthorizeWith::Error
            } else {
                AuthorizeWith::Filter
            }),
            transaction: Some(transaction),
            return_records: Some(true),
            return_errors: Some(true),
            notify: Some(true),
            // Already part of the changeset.
            filter: None,
            ..opts
        };
        let mut request = Request::new(domain, resource, action.clone(), params, opts);
        request.atomic_changeset = Some(Box::new(changeset.clone()));
        let result = request.run_query(query);

        let fail = |errors: Vec<AshError>| {
            let mut subject = changeset.clone();
            subject.errors.clear();
            Err(to_error_class_for(errors, subject.into()))
        };
        if result.status != BulkStatus::Success {
            return fail(result.errors.unwrap_or_default());
        }
        let notifications = result.notifications.filter(|_| return_notifications);
        match result.records.unwrap_or_default().pop() {
            Some(record) => Ok((record, notifications.unwrap_or_default())),
            None => fail(vec![
                AshError::new(ErrorKind::StaleRecord)
                    .resource(resource)
                    .with("filter", data.primary_key()),
            ]),
        }
    }
}
