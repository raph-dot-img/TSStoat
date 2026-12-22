//! Life of the program: command line, launch of the interface, clean stop.
#![forbid(unsafe_code)]

pub mod backend;
pub mod backup;
pub mod cli;
pub mod doctor;
pub mod hardening;
pub mod paths;
pub mod release;
pub mod run;
mod texts;
pub mod update;
