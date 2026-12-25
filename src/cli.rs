//! Command-line interface.

use std::{ffi::OsString, path::PathBuf};

use anyhow::{Context, bail};

/// Text printed by `--help`.
pub const USAGE: &str = "\
Usage: gulfstream [--config PATH] [COMMAND]

Commands:
  serve                 Run the server (default)
  check-config          Validate the configuration and exit
  admin grant EMAIL     Give an account the administrator role
  admin revoke EMAIL    Remove the administrator role from an account

Options:
  --config PATH         Configuration file (default: $GULFSTREAM_CONFIG)
  -h, --help            Print this help
  -V, --version         Print the version";

/// Action selected on the command line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    Serve,
    CheckConfig,
    GrantAdmin(String),
    RevokeAdmin(String),
    Help,
    Version,
}

/// Parsed command line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Arguments {
    pub config: Option<PathBuf>,
    pub command: Command,
}

impl Arguments {
    /// Parses arguments without the program name.
    ///
    /// # Errors
    ///
    /// Returns an error for unknown options, commands or missing values.
    pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> anyhow::Result<Self> {
        let mut arguments = arguments.into_iter();
        let mut config = None;
        let mut words = Vec::new();
        while let Some(argument) = arguments.next() {
            match argument.to_str() {
                Some("--config") => {
                    if config.is_some() {
                        bail!("--config may only be specified once");
                    }
                    config = Some(PathBuf::from(
                        arguments.next().context("--config requires a path")?,
                    ));
                }
                Some("-h" | "--help") => {
                    return Ok(Self {
                        config,
                        command: Command::Help,
                    });
                }
                Some("-V" | "--version") => {
                    return Ok(Self {
                        config,
                        command: Command::Version,
                    });
                }
                Some(word) if !word.starts_with('-') => words.push(word.to_owned()),
                _ => bail!("unsupported option: {}", argument.display()),
            }
        }
        let words = words.iter().map(String::as_str).collect::<Vec<_>>();
        let command = match words.as_slice() {
            [] | ["serve"] => Command::Serve,
            ["check-config"] => Command::CheckConfig,
            ["admin", "grant", email] => Command::GrantAdmin((*email).to_owned()),
            ["admin", "revoke", email] => Command::RevokeAdmin((*email).to_owned()),
            _ => bail!("unsupported command: {}\n\n{USAGE}", words.join(" ")),
        };
        Ok(Self { config, command })
    }

    /// The configuration path from `--config` or `GULFSTREAM_CONFIG`.
    ///
    /// # Errors
    ///
    /// Returns an error when neither is set.
    pub fn config_path(&self) -> anyhow::Result<PathBuf> {
        self.config
            .clone()
            .or_else(|| std::env::var_os("GULFSTREAM_CONFIG").map(PathBuf::from))
            .context("configuration path is required via --config or GULFSTREAM_CONFIG")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> anyhow::Result<Arguments> {
        Arguments::parse(arguments.iter().map(OsString::from))
    }

    #[test]
    fn commands_and_options_are_parsed() {
        assert_eq!(parse(&[]).expect("default").command, Command::Serve);
        let arguments =
            parse(&["admin", "grant", "a@b.test", "--config", "x.toml"]).expect("grant");
        assert_eq!(
            arguments.command,
            Command::GrantAdmin("a@b.test".to_owned())
        );
        assert_eq!(arguments.config, Some(PathBuf::from("x.toml")));
        assert_eq!(parse(&["--help"]).expect("help").command, Command::Help);
    }

    #[test]
    fn invalid_arguments_are_rejected() {
        for arguments in [
            &["--unknown"][..],
            &["--config"],
            &["admin", "grant"],
            &["launch"],
            &["--config", "a", "--config", "b"],
        ] {
            assert!(parse(arguments).is_err(), "{arguments:?}");
        }
    }
}
