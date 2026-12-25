//! Gulfstream is a self-hosted video server. This library holds the
//! configuration types and the entry points used by the `gulfstream` program:
//! load a [`Config`] and pass it to [`run`].
//!
//! Guides and the API reference are in the
//! [documentation](https://gulfstream-rs.github.io/gulfstream/).
#![forbid(unsafe_code)]

mod application;
mod auth;
mod cookie;
mod domain;
mod error;
mod http;
mod infrastructure;
mod runtime;
mod state;
mod util;
mod workers;

pub mod cli;
pub mod config;

pub use config::Config;
pub use runtime::{run, set_administrator};
