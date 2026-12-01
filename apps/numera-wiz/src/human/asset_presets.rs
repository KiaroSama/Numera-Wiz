//! Typed saved asset view commands for the owner settings catalog.
use super::*;
use nw_domain::projects::{EntityId, Revision, asset_presets as model};

#[derive(Args)]
pub struct EditContext {
    #[arg(long)]
    preset: String,
    #[arg(long)]
    expected_revision: String,
    #[command(flatten)]
    identity: MutationIdentity,
}

#[derive(Subcommand)]
pub enum AssetViewPresets {
    /// List this principal's saved asset views.
    List,
    /// Save a new named filter and display order.
    Save {
        #[arg(long)]
        name: String,
        /// Current asset-view settings catalog revision.
        #[arg(long)]
        expected_revision: String,
        /// UTF-8 JSON with optional filter and sort fields.
        #[arg(long)]
        options: PathBuf,
        #[command(flatten)]
        identity: MutationIdentity,
    },
    /// Rename an existing preset by its stable ID.
    Rename {
        #[command(flatten)]
        context: EditContext,
        #[arg(long)]
        name: String,
    },
    /// Remove an existing preset by its stable ID.
    Remove {
        #[command(flatten)]
        context: EditContext,
    },
}

pub(super) fn prepare(command: AssetViewPresets) -> Result<Request> {
    let (command, params, identity) = match command {
        AssetViewPresets::List => return Ok(query(model::LIST, json!({}))),
        AssetViewPresets::Save {
            name,
            expected_revision,
            options,
            identity,
        } => {
            nw_domain::projects::label(&name)?;
            let options: model::Options = commands::parse(document(&options)?)?;
            options.validate()?;
            let input = model::Save {
                name,
                expected_revision: Revision::parse(&expected_revision)?,
                options,
            };
            (model::SAVE, serde_json::to_value(input)?, identity)
        }
        AssetViewPresets::Rename { context, name } => {
            nw_domain::projects::label(&name)?;
            let input = model::Rename {
                preset_id: EntityId::parse(context.preset)?,
                expected_revision: Revision::parse(&context.expected_revision)?,
                name,
            };
            (
                model::RENAME,
                serde_json::to_value(input)?,
                context.identity,
            )
        }
        AssetViewPresets::Remove { context } => {
            let input = model::Remove {
                preset_id: EntityId::parse(context.preset)?,
                expected_revision: Revision::parse(&context.expected_revision)?,
            };
            (
                model::REMOVE,
                serde_json::to_value(input)?,
                context.identity,
            )
        }
    };
    let mut request = query(command, params);
    identity.apply(&mut request)?;
    Ok(request)
}
