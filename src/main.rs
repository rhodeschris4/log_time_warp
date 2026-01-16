use anyhow::Result;
use clap::Parser;

fn main() -> Result<()> {
    let cli = logwarp::cli::Cli::parse();
    logwarp::run(cli)
}
