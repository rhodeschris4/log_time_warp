pub mod cli;
pub mod metrics;
pub mod model;
pub mod latency;
pub mod parser;
pub mod replay;
pub mod report;
pub mod source;
pub mod summary;
pub mod ui;
pub mod util;
pub mod filter;
pub mod highlight;

use anyhow::Result;
use cli::Commands;

pub fn run(cli: cli::Cli) -> Result<()> {
    match cli.command {
        Commands::Replay(args) => replay::run(args),
        Commands::Summary(args) => summary::run(args),
    }
}
