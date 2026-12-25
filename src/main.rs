use gulfstream::{
    Config,
    cli::{Arguments, Command, USAGE},
    run, set_administrator,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let arguments = Arguments::parse(std::env::args_os().skip(1))?;
    let load = || Config::load(&arguments.config_path()?);
    match &arguments.command {
        Command::Help => println!("{USAGE}"),
        Command::Version => println!("gulfstream {}", env!("CARGO_PKG_VERSION")),
        Command::CheckConfig => {
            load()?;
            println!("configuration is valid");
        }
        Command::GrantAdmin(email) => {
            set_administrator(&load()?, email, true).await?;
            println!("{email} is now an administrator");
        }
        Command::RevokeAdmin(email) => {
            set_administrator(&load()?, email, false).await?;
            println!("{email} is no longer an administrator");
        }
        Command::Serve => run(load()?).await?,
    }
    Ok(())
}
