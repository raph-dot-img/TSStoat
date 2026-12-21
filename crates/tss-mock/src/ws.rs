//! Event connection of the simulated server.

use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::server::{Shared, lock};
use crate::world::{Connection, Outgoing, Record, World, text};

static NEXT: AtomicU64 = AtomicU64::new(0);

pub(crate) async fn upgrade(
    State(shared): State<Shared>,
    Query(query): Query<Vec<(String, String)>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    {
        let mut world = lock(&shared);
        for (key, value) in &query {
            match (key.as_str(), value.as_str()) {
                ("version", "1") | ("format", "json") | ("ready", _) => {}
                // A token in the address would end in the logs of a proxy.
                _ => world.violations.push(format!("WEBSOCKET: parameter {key}")),
            }
        }
    }
    let fields = query
        .into_iter()
        .filter(|(key, _)| key == "ready")
        .map(|(_, field)| field)
        .collect();
    upgrade.on_upgrade(move |socket| connection(socket, shared, fields))
}

fn frame(event: &Value) -> Message {
    Message::text(event.to_string())
}

async fn connection(mut socket: WebSocket, shared: Shared, fields: Vec<String>) {
    let Some(first) = receive(&mut socket).await else {
        return;
    };
    let token = if first["type"] == "Authenticate" {
        text(&first["token"]).to_owned()
    } else {
        String::new()
    };
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (sender, mut outgoing) = mpsc::unbounded_channel();
    let opened = {
        let mut world = lock(&shared);
        let session = world
            .sessions
            .iter()
            .find(|session| session.token == token)
            .map(|s| (s.user.clone(), s.id.clone()));
        session.map(|(user, session)| {
            let first_connection = !world
                .connections
                .iter()
                .any(|connection| connection.user == user);
            world.connections.push(Connection {
                id,
                user: user.clone(),
                session,
                sender,
                held: None,
            });
            let ready = world.ready(&user, &fields);
            if first_connection {
                world.user_update(&user, &json!({ "online": true }), &json!([]));
            }
            (user, ready, world.hostility.silent)
        })
    };
    let Some((user, ready, silent)) = opened else {
        let error = json!({ "type": "Error", "data": { "type": "InvalidSession", "location": "tss-mock" } });
        let _ = socket.send(frame(&error)).await;
        let _ = socket.close().await;
        return;
    };
    let mut alive = silent
        || (socket
            .send(frame(&json!({ "type": "Authenticated" })))
            .await
            .is_ok()
            && socket.send(frame(&ready)).await.is_ok());
    let (mut write, mut read) = socket.split();
    while alive {
        tokio::select! {
            message = read.next() => {
                let answer = match message {
                    Some(Ok(Message::Text(message))) => command(&mut lock(&shared), &user, &message),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => None,
                };
                if let Some(answer) = answer {
                    alive = write.send(frame(&answer)).await.is_ok();
                }
            }
            event = outgoing.recv() => match event {
                Some(Outgoing::Text(event)) => {
                    if !lock(&shared).hostility.silent {
                        alive = write.send(Message::text(event)).await.is_ok();
                    }
                }
                Some(Outgoing::Cut) | None => alive = false,
            }
        }
    }
    let mut world = lock(&shared);
    world.connections.retain(|connection| connection.id != id);
    if !world
        .connections
        .iter()
        .any(|connection| connection.user == user)
    {
        world.user_update(&user, &json!({ "online": false }), &json!([]));
    }
}

async fn receive(socket: &mut WebSocket) -> Option<Value> {
    match socket.recv().await?.ok()? {
        Message::Text(message) => serde_json::from_str(&message).ok(),
        _ => None,
    }
}

/// Runs a frame of the client. Returns the answer for this connection.
fn command(world: &mut World, user: &str, message: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(message).unwrap_or_default();
    if value["type"] != "Ping" {
        world.records.push(Record {
            operation: "WEBSOCKET".into(),
            path: String::new(),
            user: user.into(),
            body: message.as_bytes().to_vec(),
        });
    }
    let typing = |kind: &str| json!({ "type": kind, "id": value["channel"], "user": user });
    let event = match text(&value["type"]) {
        "Ping" if value["data"].is_u64() => {
            return (!world.hostility.silent)
                .then(|| json!({ "type": "Pong", "data": value["data"] }));
        }
        "BeginTyping" => typing("ChannelStartTyping"),
        "EndTyping" => typing("ChannelStopTyping"),
        "Subscribe" if world.is_member(text(&value["server_id"]), user) => return None,
        other => {
            world.violations.push(format!("WEBSOCKET: frame {other}"));
            return None;
        }
    };
    world.publish_channel(text(&value["channel"]), &event);
    None
}
