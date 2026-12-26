use std::process::ExitCode;

use aitrack_core::Core;
use aitrack_core::data::empty_state::{usage_empty_message, usage_empty_window_message};
use aitrack_core::data::wrapped::wrapped;
use aitrack_core::display::style;
use aitrack_core::display::wrapped::render_wrapped;
use clap::Args;
use serde_json::json;

use super::args::{PROVIDERS_HELP, Providers, parse_providers, parse_year};
use super::report::{load, not_configured, print_empty_result};
use crate::Outcome;
use crate::json::print_json_command;

#[derive(Args)]
pub struct WrappedArgs {
    /// calendar year to recap (default: the current one so far)
    #[arg(long, value_name = "year", value_parser = parse_year)]
    pub year: Option<i16>,
    #[arg(long, value_name = "list", help = PROVIDERS_HELP, value_parser = parse_providers)]
    pub providers: Option<Providers>,
    /// name the top projects, not only how many there were
    #[arg(long)]
    pub projects: bool,
    /// leave out estimated costs
    #[arg(long)]
    pub no_cost: bool,
    /// print machine-readable JSON
    #[arg(long)]
    pub json: bool,
}

pub fn run(core: &Core, args: &WrappedArgs) -> Outcome {
    let today = core.clock.today();
    let year = args.year.unwrap_or_else(|| today.year());
    let providers = args.providers.as_deref();
    let loaded = load(core, providers, None)?;
    let recap = loaded.as_ref().and_then(|l| wrapped(&l.zoned.provider_data, year, today));
    let Some(recap) = recap else {
        let message = if loaded.is_none() {
            usage_empty_message(not_configured(core), providers.unwrap_or_default())
        } else {
            usage_empty_window_message(Some(&year.to_string()))
        };
        print_empty_result(core, "wrapped", args.json, &message, json!({ "year": year, "total": null }));
        return Ok(ExitCode::SUCCESS);
    };
    let recap = if args.no_cost { recap.without_cost() } else { recap };
    if args.json {
        let mut payload = serde_json::to_value(&recap)?;
        if !args.projects
            && let Some(fields) = payload.as_object_mut()
        {
            fields.remove("projects");
        }
        print_json_command("wrapped", payload);
    } else {
        core.output.info(&render_wrapped(&recap, args.projects, style::enabled()));
    }
    Ok(ExitCode::SUCCESS)
}
