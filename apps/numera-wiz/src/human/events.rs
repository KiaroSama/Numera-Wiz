//! Typed CLI for the owner's per-principal event display.
use super::*;
use nw_domain::{events, projects::Revision};

#[derive(Args)]
pub struct Filters {
    #[arg(long, value_parser = ["completed", "failed"])]
    outcome: Option<String>,
    #[arg(long)]
    command_prefix: Option<String>,
}

impl Filters {
    fn prepare(self) -> Result<events::Filter> {
        let filter: events::Filter =
            commands::parse(json!({"outcome":self.outcome,"command_prefix":self.command_prefix}))?;
        filter.validate()?;
        Ok(filter)
    }
}

#[derive(Subcommand)]
pub enum Events {
    /// Read the most recent matching command activity.
    List {
        #[command(flatten)]
        filters: Filters,
        #[arg(long, default_value_t = 64)]
        limit: usize,
    },
    /// Clear matching events through a cursor returned by events list.
    Clear {
        #[arg(long)]
        owner_epoch: String,
        #[arg(long)]
        through: String,
        #[command(flatten)]
        filters: Filters,
    },
}

impl Events {
    pub(super) fn prepare(self) -> Result<Request> {
        Ok(match self {
            Self::List { filters, limit } => {
                if !(1..=events::MAX_PAGE).contains(&limit) {
                    return Err(DomainError::new(
                        "VALIDATION_ERROR",
                        "Choose an event page size from 1 to 128",
                    )
                    .into());
                }
                query(
                    events::LIST,
                    json!(events::ListInput {
                        filter: filters.prepare()?,
                        limit
                    }),
                )
            }
            Self::Clear {
                owner_epoch,
                through,
                filters,
            } => {
                nw_domain::projects::validate_id(&owner_epoch)?;
                query(
                    events::CLEAR,
                    json!(events::ClearInput {
                        owner_epoch,
                        through: Revision::parse(&through)?,
                        filter: filters.prepare()?
                    }),
                )
            }
        })
    }
}
