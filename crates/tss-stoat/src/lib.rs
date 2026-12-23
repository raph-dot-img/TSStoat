//! REST, WebSocket and file client for a Stoat instance.
//!
//! This crate knows nothing about cryptography. It treats the instance as hostile: it checks
//! identifiers, channels, sizes and types, and it never logs message content or tokens.
//!
//! Every function that publishes something on Stoat takes a [`HumanAction`] (invariant I9).
#![forbid(unsafe_code)]

mod action;
mod api;
mod error;
mod http;
mod ids;
mod instance;
mod net;
mod proxy;
mod ratelimit;
mod routes;
mod text;
mod tls;

pub mod events;
pub mod gateway;
pub mod media;
pub mod model;
pub mod permissions;
pub mod state;

pub use action::HumanAction;
pub use api::auth::{Credentials, LoginOutcome, MfaAnswer, Session};
pub use api::messages::{
    CatchUp, MessagePage, MessageQuery, Nonce, OutgoingMessage, Reply, SearchQuery, Sort,
};
pub use api::*;
pub use error::{ApiErrorKind, Delivery, Error, Result};
pub use http::{ClientConfig, ServerAction, client_builder};
pub use ids::{EmojiRef, FileId, Id, InviteCode};
pub use instance::{ApiUrl, Instance, Limits, UserLimits};
pub use proxy::Proxy;
pub use routes::Route;
pub use text::Text;
pub use tls::client_config as tls_config;
