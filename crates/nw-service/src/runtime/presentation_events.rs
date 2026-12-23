//! Current-session command journal. Durable receipts and trace logs are independent.
use super::*;
use nw_domain::{events, projects::Revision};
use std::collections::VecDeque;
#[cfg(test)]
pub(super) mod tests;

const RETAINED: usize = 512;

#[derive(Default)]
pub(super) struct Journal {
    last: u64,
    entries: VecDeque<(String, events::Entry)>,
}

impl Journal {
    fn record(&mut self, principal: String, command: String, code: &str) {
        let Some(sequence) = self.last.checked_add(1) else {
            return;
        };
        self.last = sequence;
        if self.entries.len() == RETAINED {
            self.entries.pop_front();
        }
        self.entries.push_back((
            principal,
            events::Entry {
                sequence: Revision(sequence),
                command,
                code: code.into(),
                outcome: if code == "OK" {
                    events::Outcome::Completed
                } else {
                    events::Outcome::Failed
                },
            },
        ));
    }
}

impl Service {
    pub(super) fn record_presentation_event(
        &self,
        principal: String,
        command: String,
        result: &Result<Response>,
    ) {
        let code = match result {
            Ok(response) if response.ok => "OK",
            Ok(response) => response
                .error
                .as_ref()
                .map_or("COMMAND_FAILED", |error| error.code.as_str()),
            Err(error) => error.code.as_str(),
        };
        if let Ok(mut journal) = self.presentation_events.lock() {
            journal.record(principal, command, code);
        }
    }

    pub(super) fn list_presentation_events(
        &self,
        context: &Context,
        input: events::ListInput,
        policy: Option<&AccessProfile>,
    ) -> Result<events::Page> {
        input.filter.validate()?;
        if !(1..=events::MAX_PAGE).contains(&input.limit) {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Choose an event page size from 1 to 128",
            ));
        }
        let journal = self.presentation_events.lock().map_err(|_| lock_error())?;
        let entries: Vec<_> = journal
            .entries
            .iter()
            .rev()
            .filter(|(principal, row)| {
                principal == &context.principal
                    && input.filter.matches(row)
                    && policy.is_none_or(|policy| policy.allows_command(&row.command))
            })
            .take(input.limit)
            .map(|(_, row)| row.clone())
            .collect();
        Ok(events::Page {
            owner_epoch: self.epoch.clone(),
            through: entries.first().map_or(Revision(0), |row| row.sequence),
            filter: input.filter,
            entries,
        })
    }

    pub(super) fn clear_presentation_events(
        &self,
        context: &Context,
        input: events::ClearInput,
        policy: Option<&AccessProfile>,
    ) -> Result<events::Cleared> {
        input.filter.validate()?;
        if input.owner_epoch != self.epoch {
            return Err(DomainError::new(
                "STALE_SESSION",
                "Refresh events after the owner restarts",
            ));
        }
        let mut journal = self.presentation_events.lock().map_err(|_| lock_error())?;
        if input.through.0 > journal.last {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                "Event cursor is outside this owner session",
            ));
        }
        let before = journal.entries.len();
        journal.entries.retain(|(principal, row)| {
            principal != &context.principal
                || row.sequence > input.through
                || !input.filter.matches(row)
                || policy.is_some_and(|policy| !policy.allows_command(&row.command))
        });
        Ok(events::Cleared {
            through: input.through,
            cleared: before - journal.entries.len(),
        })
    }
}
