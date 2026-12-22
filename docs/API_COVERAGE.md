# Coverage of the Stoat API

Source: `docs/vendor/stoat/openapi.json`, version 0.16.6 (the production version), 131 API endpoints. 97 are in scope. 34 are out of scope.

- **Client**: function of `tss-stoat`. **State**: state in `tss-stoat`.
- **Interface**: module of the core that executes the order of the interface, or reason for its absence. A function without a module exists and is tested in `tss-stoat`, but the program does not call it.
- **Test**: a test in `crates/tss-stoat/tests/it` that calls the function.
- A test compares this table, the frozen spec and the code of the client.

| API endpoint | Function, or reason for exclusion | Client | State | Interface | Test |
|---|---|---|---|---|---|
| `GET /` | Discovery of the instance and its limits | `Connector::discover` | done | `tss_core::session` | `hostile::i6_giant_answers_are_cut` |
| `GET /users/@me` | Profile of the connected account | `fetch_self` | done | not needed: the initial state and the events already give this data | `account::login_without_second_factor` |
| `GET /users/{target}` | Profiles | `fetch_user` | done | `tss_core::clear` | `media::avatars_are_relayed` |
| `PATCH /users/{target}` | Status, presence, display name, avatar and profile | `edit_self` | done | `tss_core::clear` | `gateway::first_state_and_live_changes` |
| `GET /users/{target}/flags` | Profiles: suspended or deleted account | `fetch_user_flags` | done | not needed: the profile already contains this data | `users::profile_is_edited` |
| `PATCH /users/@me/username` | Account settings | `change_username` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::account_details_change` |
| `GET /users/{target}/default_avatar` | Default avatar, through the relay | `MediaClient::default_avatar` | done | not needed: the interface draws the initials, without a request | `media::avatars_are_relayed` |
| `GET /users/{target}/profile` | Profiles | `fetch_profile` | done | `tss_core::clear` | `users::profile_is_edited` |
| `GET /users/dms` | List of private messages | `fetch_dms` | done | not needed: the initial state and the events already give this data | `users::conversations_and_groups` |
| `GET /users/{target}/dm` | Open a private message (creates the channel: a write in the sense of I9) | `open_dm` | done | `tss_core::clear` | `requests::rate_limits_are_respected` |
| `GET /users/{target}/mutual` | Profiles: mutual friends and servers | `fetch_mutual` | done | `tss_core::clear` | `users::conversations_and_groups` |
| `PUT /users/{target}/friend` | Friends: accept or request | `accept_friend` | done | `tss_core::clear` | `users::friendship_goes_through_its_states` |
| `DELETE /users/{target}/friend` | Friends: remove, refuse, cancel | `remove_friend` | done | `tss_core::clear` | `users::friendship_goes_through_its_states` |
| `PUT /users/{target}/block` | Blocking | `block_user` | done | `tss_core::clear` | `users::friendship_goes_through_its_states` |
| `DELETE /users/{target}/block` | Unblocking | `unblock_user` | done | `tss_core::clear` | `users::friendship_goes_through_its_states` |
| `POST /users/friend` | Friends: request by name#0000 | `send_friend_request` | done | `tss_core::clear` | `users::friendship_goes_through_its_states` |
| `POST /bots/create` | bot management: outside section 10 of the spec | | out of scope | | |
| `GET /bots/{target}/invite` | bot management: outside section 10 of the spec | | out of scope | | |
| `POST /bots/{target}/invite` | bot management: outside section 10 of the spec | | out of scope | | |
| `GET /bots/{bot_id}` | bot management: outside section 10 of the spec | | out of scope | | |
| `DELETE /bots/{bot_id}` | bot management: outside section 10 of the spec | | out of scope | | |
| `PATCH /bots/{bot_id}` | bot management: outside section 10 of the spec | | out of scope | | |
| `GET /bots/@me` | bot management: outside section 10 of the spec | | out of scope | | |
| `GET /bots/{bot_id}/discover` | public directory (Discover): publication request, to do in the official client | | out of scope | | |
| `PUT /bots/{bot_id}/discover` | public directory (Discover): publication request, to do in the official client | | out of scope | | |
| `DELETE /bots/{bot_id}/discover` | public directory (Discover): publication request, to do in the official client | | out of scope | | |
| `PUT /channels/{target}/ack/{message}` | Read receipt | `ack_message` | done | `tss_core::clear` | `messages::plain_message_arrives_at_the_other_side` |
| `GET /channels/{target}` | Channels | `fetch_channel` | done | not needed: the initial state and the events already give this data | `hostile::i6_an_added_member_is_visible` |
| `DELETE /channels/{target}` | Close a DM, leave a group, delete a channel | `delete_channel` | done | `tss_core::clear` | `gateway::first_state_and_live_changes` |
| `PATCH /channels/{target}` | Settings of a channel or a group | `edit_channel` | done | `tss_core::clear` | `servers::channels_are_managed` |
| `GET /channels/{target}/members` | Members of a group | `fetch_group_members` | done | not needed: the initial state and the events already give this data | `users::conversations_and_groups` |
| `POST /channels/{target}/invites` | Invitations | `create_invite` | done | `tss_core::clear` | `servers::server_is_edited_and_left` |
| `GET /channels/{target}/messages` | History and catch-up | `fetch_messages` | done | `tss_core::live` | `gateway::i2_the_token_is_never_in_an_address` |
| `POST /channels/{target}/messages` | Sending, reply, mention, attachments | `send_message` | done | `tss_core::outbox` | `gateway::first_state_and_live_changes` |
| `POST /channels/{target}/search` | Search, pinned messages | `search_messages` | done | `tss_core::live` | `messages::search_finds_plain_text` |
| `POST /channels/{target}/messages/{msg}/pin` | Pinning | `pin_message` | done | `tss_core::live` | `servers::members_are_moderated_with_a_reason` |
| `DELETE /channels/{target}/messages/{msg}/pin` | Pinning | `unpin_message` | done | `tss_core::live` | `servers::members_are_moderated_with_a_reason` |
| `GET /channels/{target}/messages/{msg}` | Quoted message outside the screen | `fetch_message` | done | `tss_core::live` | `hostile::i6_forged_authors_and_channels_are_refused` |
| `DELETE /channels/{target}/messages/{msg}` | Deletion | `delete_message` | done | `tss_core::live` | `messages::replies_mentions_edits_and_deletions` |
| `PATCH /channels/{target}/messages/{msg}` | Edit | `edit_message` | done | `tss_core::live` | `messages::replies_mentions_edits_and_deletions` |
| `DELETE /channels/{target}/messages/bulk` | Moderation: bulk deletion | `bulk_delete_messages` | done | `tss_core::live` | `servers::members_are_moderated_with_a_reason` |
| `POST /channels/create` | Groups | `create_group` | done | `tss_core::clear` | `gateway::first_state_and_live_changes` |
| `PUT /channels/{group_id}/recipients/{member_id}` | Groups | `add_group_member` | done | `tss_core::clear` | `users::conversations_and_groups` |
| `DELETE /channels/{group_id}/recipients/{member_id}` | Groups | `remove_group_member` | done | `tss_core::clear` | `users::conversations_and_groups` |
| `POST /channels/{target}/join_call` | audio and video calls outside v1 (LiveKit) | | out of scope | | |
| `PUT /channels/{target}/end_ring/{target_user}` | audio and video calls outside v1 (LiveKit) | | out of scope | | |
| `PUT /channels/{target}/permissions/{role_id}` | Permissions of a channel | `set_channel_role_permissions` | done | `tss_core::clear` | `servers::roles_and_permissions_match_the_server` |
| `PUT /channels/{target}/permissions/default` | Permissions of a channel or a group | `set_channel_default_permissions` | done | `tss_core::clear` | `servers::roles_and_permissions_match_the_server` |
| `PUT /channels/{target}/messages/{msg}/reactions/{emoji}` | Reactions | `add_reaction` | done | `tss_core::live` | `messages::reactions_and_pins` |
| `DELETE /channels/{target}/messages/{msg}/reactions/{emoji}` | Reactions | `remove_reaction` | done | `tss_core::live` | `messages::reactions_and_pins` |
| `DELETE /channels/{target}/messages/{msg}/reactions` | Moderation of reactions | `clear_reactions` | done | `tss_core::live` | `servers::members_are_moderated_with_a_reason` |
| `GET /channels/{channel_id}/webhooks` | Server management: webhooks | `fetch_webhooks` | done | not requested: a webhook serves a robot, and its address contains a secret | `servers::emojis_and_webhooks` |
| `POST /channels/{channel_id}/webhooks` | Server management: webhooks | `create_webhook` | done | not requested: a webhook serves a robot, and its address contains a secret | `servers::emojis_and_webhooks` |
| `POST /servers/create` | Servers | `create_server` | done | `tss_core::clear` | `servers::server_is_edited_and_left` |
| `GET /servers/{target}` | Servers | `fetch_server` | done | not needed: the initial state and the events already give this data | `servers::server_is_edited_and_left` |
| `DELETE /servers/{target}` | Leave or delete a server | `delete_or_leave_server` | done | `tss_core::clear` | `servers::server_is_edited_and_left` |
| `PATCH /servers/{target}` | Server management: name, icon, categories | `edit_server` | done | `tss_core::clear` | `servers::server_is_edited_and_left` |
| `PUT /servers/{target}/ack` | Mark a server as read | `ack_server` | done | `tss_core::administration` | `servers::channels_are_managed` |
| `POST /servers/{server}/channels` | Server management: channels | `create_server_channel` | done | `tss_core::clear` | `servers::channels_are_managed` |
| `GET /servers/{target}/members` | List of members | `fetch_members` | done | `tss_core::clear` | `servers::members_are_moderated_with_a_reason` |
| `GET /servers/{server_id}/members/{member_id}` | Members | `fetch_member` | done | `tss_core::clear` | `servers::roles_and_permissions_match_the_server` |
| `DELETE /servers/{server_id}/members/{member_id}` | Moderation: kick | `kick_member` | done | `tss_core::clear` | `servers::members_are_moderated_with_a_reason` |
| `PATCH /servers/{server_id}/members/{member_id}` | Nickname, roles, timeout | `edit_member` | done | `tss_core::clear` | `servers::roles_and_permissions_match_the_server` |
| `GET /servers/{target}/members_experimental_query` | route marked experimental by the server; the search uses the local list of members | | out of scope | | |
| `PUT /servers/{server}/bans/{target}` | Moderation: ban | `ban_member` | done | `tss_core::clear` | `servers::members_are_moderated_with_a_reason` |
| `DELETE /servers/{server}/bans/{target}` | Moderation: lift a ban | `unban_member` | done | `tss_core::clear` | `servers::members_are_moderated_with_a_reason` |
| `GET /servers/{target}/bans` | Moderation: list of bans | `fetch_bans` | done | `tss_core::clear` | `servers::members_are_moderated_with_a_reason` |
| `GET /servers/{target}/invites` | Management of invitations | `fetch_server_invites` | done | `tss_core::clear` | `servers::server_is_edited_and_left` |
| `POST /servers/{target}/roles` | Roles | `create_role` | done | `tss_core::clear` | `servers::roles_and_permissions_match_the_server` |
| `GET /servers/{target}/roles/{role_id}` | Roles | `fetch_role` | done | not needed: the initial state and the events already give this data | `servers::roles_and_permissions_match_the_server` |
| `DELETE /servers/{target}/roles/{role_id}` | Roles | `delete_role` | done | `tss_core::clear` | `servers::roles_and_permissions_match_the_server` |
| `PATCH /servers/{target}/roles/{role_id}` | Roles | `edit_role` | done | `tss_core::clear` | `servers::roles_and_permissions_match_the_server` |
| `PUT /servers/{target}/permissions/{role_id}` | Permissions of a role | `set_server_role_permissions` | done | `tss_core::clear` | `servers::roles_and_permissions_match_the_server` |
| `PUT /servers/{target}/permissions/default` | Default permissions | `set_server_default_permissions` | done | `tss_core::clear` | `servers::roles_and_permissions_match_the_server` |
| `GET /servers/{target}/emojis` | Emojis | `fetch_server_emojis` | done | not needed: the initial state and the events already give this data | `servers::emojis_and_webhooks` |
| `PATCH /servers/{target}/roles/ranks` | Order of the roles | `edit_role_ranks` | done | `tss_core::administration` | `servers::roles_and_permissions_match_the_server` |
| `GET /servers/{target}/audit_logs` | Audit log | `fetch_audit_logs` | done | `tss_core::administration` | `servers::members_are_moderated_with_a_reason` |
| `GET /servers/{server}/discover` | public directory (Discover): publication request, to do in the official client | | out of scope | | |
| `PUT /servers/{server}/discover` | public directory (Discover): publication request, to do in the official client | | out of scope | | |
| `DELETE /servers/{server}/discover` | public directory (Discover): publication request, to do in the official client | | out of scope | | |
| `GET /invites/{target}` | Invitations: preview | `fetch_invite` | done | `tss_core::clear` | `servers::server_is_edited_and_left` |
| `POST /invites/{target}` | Invitations: join | `join_invite` | done | `tss_core::clear` | `servers::server_is_edited_and_left` |
| `DELETE /invites/{target}` | Invitations: delete | `delete_invite` | done | `tss_core::clear` | `servers::server_is_edited_and_left` |
| `GET /custom/emoji/{emoji_id}` | Emojis of another server | `fetch_emoji` | done | `tss_core::administration` | `servers::emojis_and_webhooks` |
| `PUT /custom/emoji/{emoji_id}` | Server management: emojis | `create_emoji` | done | `tss_core::administration` | `servers::emojis_and_webhooks` |
| `DELETE /custom/emoji/{emoji_id}` | Server management: emojis | `delete_emoji` | done | `tss_core::administration` | `servers::emojis_and_webhooks` |
| `PATCH /custom/emoji/{emoji_id}` | Server management: emojis | `edit_emoji` | done | `tss_core::administration` | `servers::emojis_and_webhooks` |
| `POST /safety/report` | Report | `report_content` | done | `tss_core::reports` | `users::content_is_reported` |
| `POST /auth/account/create` | account creation and recovery, CAPTCHA: official client | | out of scope | | |
| `POST /auth/account/reverify` | account creation and recovery, CAPTCHA: official client | | out of scope | | |
| `PUT /auth/account/delete` | account creation and recovery, CAPTCHA: official client | | out of scope | | |
| `POST /auth/account/delete` | account deletion: irreversible and confirmed by e-mail, official client | | out of scope | | |
| `GET /auth/account/` | Account settings | `fetch_account` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::account_details_change` |
| `POST /auth/account/disable` | account deactivation: official client | | out of scope | | |
| `PATCH /auth/account/change/password` | Account settings | `change_password` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::account_details_change` |
| `PATCH /auth/account/change/email` | Account settings | `change_email` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::account_details_change` |
| `POST /auth/account/verify/{code}` | account creation and recovery, CAPTCHA: official client | | out of scope | | |
| `POST /auth/account/reset_password` | account creation and recovery, CAPTCHA: official client | | out of scope | | |
| `PATCH /auth/account/reset_password` | account creation and recovery, CAPTCHA: official client | | out of scope | | |
| `POST /auth/session/login` | Login, MFA | `Client::login, Client::login_mfa` | done | `tss_core::session` | `account::login_with_totp_and_with_a_recovery_code` |
| `POST /auth/session/logout` | Logout | `logout` | done | `tss_core::session` | `account::login_without_second_factor` |
| `GET /auth/session/all` | List of sessions | `fetch_sessions` | done | `tss_core::clear` | `account::login_without_second_factor` |
| `DELETE /auth/session/all` | Revocation of the other sessions | `revoke_other_sessions` | done | `tss_core::clear` | `account::sessions_are_managed_with_a_ticket` |
| `DELETE /auth/session/{id}` | Revocation of a session | `revoke_session` | done | `tss_core::clear` | `account::sessions_are_managed_with_a_ticket` |
| `PATCH /auth/session/{id}` | Name of a session | `rename_session` | done | not requested: the spec covers the list and the revocation | `account::sessions_are_managed_with_a_ticket` |
| `PUT /auth/mfa/ticket` | Confirmation of identity before a sensitive action | `create_mfa_ticket` | done | `tss_core::clear` | `account::sessions_are_managed_with_a_ticket` |
| `GET /auth/mfa/` | Security settings | `fetch_mfa_status` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::second_factor_is_managed_from_the_client` |
| `POST /auth/mfa/recovery` | Recovery codes | `fetch_recovery_codes` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::second_factor_is_managed_from_the_client` |
| `PATCH /auth/mfa/recovery` | Recovery codes | `regenerate_recovery_codes` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::second_factor_is_managed_from_the_client` |
| `GET /auth/mfa/methods` | Security settings | `fetch_mfa_methods` | done | `tss_core::administration` | `account::second_factor_is_managed_from_the_client` |
| `PUT /auth/mfa/totp` | Turn on TOTP | `enable_totp` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::login_with_totp_and_with_a_recovery_code` |
| `POST /auth/mfa/totp` | Turn on TOTP | `generate_totp_secret` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::second_factor_is_managed_from_the_client` |
| `DELETE /auth/mfa/totp` | Turn off TOTP | `disable_totp` | done | not requested: the spec covers login and sessions. The official client manages the secrets of the account | `account::second_factor_is_managed_from_the_client` |
| `GET /onboard/hello` | Account without a name: pointer to the official client | `needs_onboarding` | done | `tss_core::session` | `account::login_without_second_factor` |
| `POST /onboard/complete` | account creation and recovery, CAPTCHA: official client | | out of scope | | |
| `POST /policy/acknowledge` | Change of the terms of use | `acknowledge_policy` | done | `tss_core::administration` | `account::account_details_change` |
| `POST /push/subscribe` | Web Push goes through a third-party service: contrary to I10 | | out of scope | | |
| `POST /push/unsubscribe` | Web Push goes through a third-party service: contrary to I10 | | out of scope | | |
| `POST /sync/settings/fetch` | Order of the servers, notifications | `fetch_settings` | done | `tss_core::live` | `account::shared_settings_are_read_back` |
| `POST /sync/settings/set` | Order of the servers, notifications | `set_settings` | done | `tss_core::session` | `account::shared_settings_are_read_back` |
| `GET /sync/unreads` | Unread messages | `fetch_unreads` | done | not needed: the initial state and the events already give this data | `account::shared_settings_are_read_back` |
| `DELETE /webhooks/{webhook_id}/{token}/{message_id}` | access by webhook token: meant for external services, not for an account | | out of scope | | |
| `PATCH /webhooks/{webhook_id}/{token}/{message_id}` | access by webhook token: meant for external services, not for an account | | out of scope | | |
| `GET /webhooks/{webhook_id}/{token}` | access by webhook token: meant for external services, not for an account | | out of scope | | |
| `POST /webhooks/{webhook_id}/{token}` | access by webhook token: meant for external services, not for an account | | out of scope | | |
| `DELETE /webhooks/{webhook_id}/{token}` | access by webhook token: meant for external services, not for an account | | out of scope | | |
| `PATCH /webhooks/{webhook_id}/{token}` | access by webhook token: meant for external services, not for an account | | out of scope | | |
| `GET /webhooks/{webhook_id}` | Server management: webhooks | `fetch_webhook` | done | not requested: a webhook serves a robot, and its address contains a secret | `servers::emojis_and_webhooks` |
| `DELETE /webhooks/{webhook_id}` | Server management: webhooks | `delete_webhook` | done | not requested: a webhook serves a robot, and its address contains a secret | `servers::emojis_and_webhooks` |
| `PATCH /webhooks/{webhook_id}` | Server management: webhooks | `edit_webhook` | done | not requested: a webhook serves a robot, and its address contains a secret | `servers::emojis_and_webhooks` |
| `POST /webhooks/{webhook_id}/{token}/github` | access by webhook token: meant for external services, not for an account | | out of scope | | |

## Services outside OpenAPI

| Service | Function | Client | State |
|---|---|---|---|
| WebSocket: `Authenticate`, `Ping`, `BeginTyping`, `EndTyping`, `Subscribe` | Events, typing, presence | `Gateway` | done |
| WebSocket: received events | Synchronisation | `events::ServerEvent`, `state::StoatState` | done |
| Autumn: `POST /{tag}` | File upload with progress and cancellation | `upload_file` | done |
| Autumn: `GET /{tag}/{id}`, `GET /{tag}/{id}/{name}` | Relay of avatars, images and attachments | `MediaClient` | done |
| January: `GET /proxy` | Relay of preview images, clear conversations only | `MediaClient::proxied` | done |
| January: `GET /embed` | out of scope: the server creates the previews itself | | out of scope |
