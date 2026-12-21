//! Accepts connections, with limits. Any local program can connect without a
//! token, so none of them can hold the program or stop it from closing.
use axum::Router;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;

/// A browser opens at most six connections to one address.
const MAX_CONNECTIONS: usize = 64;
/// Also closes a connection that waits for its next request.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// Time given to the answers in progress when the program stops.
const STOP_TIMEOUT: Duration = Duration::from_secs(3);
/// After a refusal of the system, for example when no file is free.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

pub async fn serve(
    listener: TcpListener,
    app: Router,
    stop: impl Future<Output = ()>,
    stopping: watch::Sender<bool>,
) {
    let places = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut connections = JoinSet::new();
    let mut stop = std::pin::pin!(stop);
    loop {
        let stream = tokio::select! {
            () = &mut stop => break,
            Some(_) = connections.join_next() => continue,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => stream,
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "connection not accepted");
                    tokio::time::sleep(ACCEPT_PAUSE).await;
                    continue;
                }
            }
        };
        // Closing at once is better than a queue that others can fill.
        let Ok(place) = Arc::clone(&places).try_acquire_owned() else {
            continue;
        };
        let service = TowerToHyperService::new(app.clone());
        let mut stopping = stopping.subscribe();
        connections.spawn(async move {
            let _place = place;
            let connection = hyper::server::conn::http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIMEOUT)
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades();
            let mut connection = std::pin::pin!(connection);
            // An error here is a page that left: nobody can read an answer.
            tokio::select! {
                _ = connection.as_mut() => return,
                () = async { drop(stopping.wait_for(|stopping| *stopping).await) } => {}
            }
            connection.as_mut().graceful_shutdown();
            let _ = connection.await;
        });
    }
    drop(listener);
    stopping.send_replace(true);
    let all_done = async { while connections.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(STOP_TIMEOUT, all_done).await;
    connections.abort_all();
}
