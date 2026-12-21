//! Runs the simulated server alone, for tests of the real program.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use tss_mock::{MockServer, Options};

const USAGE: &str = "usage: tss-mock [--port PORT] [--rate-limits]";

fn options() -> Option<Options> {
    let mut options = Options::default();
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--port" => options.port = arguments.next()?.parse().ok()?,
            "--rate-limits" => options.rate_limits = true,
            _ => return None,
        }
    }
    Some(options)
}

#[tokio::main]
async fn main() -> ExitCode {
    let Some(options) = options() else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    match MockServer::start(options).await {
        Ok(server) => {
            // A test reads this line to find the port.
            println!("{}", server.url());
            server.wait().await;
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("cannot start: {error}");
            ExitCode::FAILURE
        }
    }
}
