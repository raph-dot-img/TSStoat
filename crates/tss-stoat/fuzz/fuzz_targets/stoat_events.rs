//! I6: whatever the server sends, the client does not stop and does not give a
//! permission to an account that is not in the channel. One line is one frame.
#![no_main]

use std::time::SystemTime;

use libfuzzer_sys::fuzz_target;
use tss_stoat::Id;
use tss_stoat::model::Channel;
use tss_stoat::permissions::Permissions;
use tss_stoat::state::StoatState;

fuzz_target!(|text: &str| {
    let Ok(me) = Id::parse("01ARZ3NDEKTSV4RRFFQ69G5F00") else {
        return;
    };
    let mut state = StoatState::new(me);
    for frame in text.lines() {
        state.read_frame(frame);
    }
    let me = state.me();
    for channel in state.channels() {
        let is_inside = match channel.server() {
            Some(server) => {
                state
                    .server(server)
                    .is_some_and(|server| server.owner == *me)
                    || state.member(server, me).is_some()
            }
            None => {
                channel.recipients().contains(me)
                    || matches!(channel, Channel::Group(group) if group.owner == *me)
            }
        };
        let permissions = state.channel_permissions(channel.id(), SystemTime::UNIX_EPOCH);
        assert!(is_inside || permissions == Permissions::NONE);
        state.is_unread(channel.id());
    }
    for server in state.servers() {
        for member in state.members(&server.id) {
            assert!(state.member(&server.id, &member.id.user).is_some());
        }
    }
});
