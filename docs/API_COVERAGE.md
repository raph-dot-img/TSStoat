# Couverture de l'API Stoat

Source : `docs/vendor/stoat/openapi.json`, version 0.16.0, 136 points d'API. 101 sont dans le périmètre. 35 sont hors périmètre.

- **Client** : fonction de `tss-stoat`. **État** : état dans `tss-stoat`.
- **Interface** : phase qui branche la fonction dans l'interface.
- **Test** : un test de `crates/tss-stoat/tests/it` qui appelle la fonction.
- Un test compare ce tableau, la spec figée et le code du client.

| Point d'API | Fonction, ou raison de l'exclusion | Client | État | Interface | Test |
|---|---|---|---|---|---|
| `GET /` | Découverte de l'instance et de ses limites | `Connector::discover` | fait | phase 6 | `hostile::i6_giant_answers_are_cut` |
| `GET /users/@me` | Profil du compte connecté | `fetch_self` | fait | phase 6 | `account::login_without_second_factor` |
| `GET /users/@me/entitlements` | abonnements payants de l'instance : aucun effet sur les fonctions de TSStoat | | hors périmètre | | |
| `GET /users/{target}` | Profils | `fetch_user` | fait | phase 6 | `media::avatars_are_relayed` |
| `PATCH /users/{target}` | Statut, présence, nom affiché, avatar et profil | `edit_self` | fait | phase 6 | `gateway::first_state_and_live_changes` |
| `GET /users/{target}/flags` | Profils : compte suspendu ou supprimé | `fetch_user_flags` | fait | phase 10 | `users::profile_is_edited` |
| `PATCH /users/@me/username` | Réglages du compte | `change_username` | fait | phase 10 | `account::account_details_change` |
| `GET /users/{target}/default_avatar` | Avatar par défaut, par le relais | `MediaClient::default_avatar` | fait | phase 6 | `media::avatars_are_relayed` |
| `GET /users/{target}/profile` | Profils | `fetch_profile` | fait | phase 6 | `users::profile_is_edited` |
| `GET /users/dms` | Liste des messages privés | `fetch_dms` | fait | phase 6 | `users::conversations_and_groups` |
| `GET /users/{target}/dm` | Ouvrir un message privé (crée le salon : écriture au sens de I9) | `open_dm` | fait | phase 6 | `requests::rate_limits_are_respected` |
| `GET /users/{target}/mutual` | Profils : amis et serveurs communs | `fetch_mutual` | fait | phase 10 | `users::conversations_and_groups` |
| `PUT /users/{target}/friend` | Amis : accepter ou demander | `accept_friend` | fait | phase 6 | `users::friendship_goes_through_its_states` |
| `DELETE /users/{target}/friend` | Amis : retirer, refuser, annuler | `remove_friend` | fait | phase 6 | `users::friendship_goes_through_its_states` |
| `PUT /users/{target}/block` | Blocage | `block_user` | fait | phase 6 | `users::friendship_goes_through_its_states` |
| `DELETE /users/{target}/block` | Déblocage | `unblock_user` | fait | phase 6 | `users::friendship_goes_through_its_states` |
| `POST /users/friend` | Amis : demande par nom#0000 | `send_friend_request` | fait | phase 6 | `users::friendship_goes_through_its_states` |
| `POST /bots/create` | gestion de bots : hors de la section 10 de la spec | | hors périmètre | | |
| `GET /bots/{target}/invite` | gestion de bots : hors de la section 10 de la spec | | hors périmètre | | |
| `POST /bots/{target}/invite` | gestion de bots : hors de la section 10 de la spec | | hors périmètre | | |
| `GET /bots/{bot_id}` | gestion de bots : hors de la section 10 de la spec | | hors périmètre | | |
| `DELETE /bots/{bot_id}` | gestion de bots : hors de la section 10 de la spec | | hors périmètre | | |
| `PATCH /bots/{bot_id}` | gestion de bots : hors de la section 10 de la spec | | hors périmètre | | |
| `GET /bots/@me` | gestion de bots : hors de la section 10 de la spec | | hors périmètre | | |
| `GET /bots/{bot_id}/discover` | annuaire public (Discover) : demande de publication, à faire dans le client officiel | | hors périmètre | | |
| `PUT /bots/{bot_id}/discover` | annuaire public (Discover) : demande de publication, à faire dans le client officiel | | hors périmètre | | |
| `DELETE /bots/{bot_id}/discover` | annuaire public (Discover) : demande de publication, à faire dans le client officiel | | hors périmètre | | |
| `PUT /channels/{target}/ack/{message}` | Accusé de lecture | `ack_message` | fait | phase 6 | `messages::plain_message_arrives_at_the_other_side` |
| `GET /channels/{target}` | Salons | `fetch_channel` | fait | phase 6 | `hostile::i6_an_added_member_is_visible` |
| `DELETE /channels/{target}` | Fermer un MP, quitter un groupe, supprimer un salon | `delete_channel` | fait | phase 6 | `gateway::first_state_and_live_changes` |
| `PATCH /channels/{target}` | Réglages d'un salon ou d'un groupe | `edit_channel` | fait | phase 10 | `servers::channels_are_managed` |
| `GET /channels/{target}/members` | Membres d'un groupe | `fetch_group_members` | fait | phase 6 | `users::conversations_and_groups` |
| `POST /channels/{target}/invites` | Invitations | `create_invite` | fait | phase 6 | `servers::server_is_edited_and_left` |
| `GET /channels/{target}/messages` | Historique et rattrapage | `fetch_messages` | fait | phase 6 | `gateway::i2_the_token_is_never_in_an_address` |
| `POST /channels/{target}/messages` | Envoi, réponse, mention, pièces jointes | `send_message` | fait | phase 6 | `gateway::first_state_and_live_changes` |
| `POST /channels/{target}/search` | Recherche, messages épinglés | `search_messages` | fait | phase 6 | `messages::search_finds_plain_text` |
| `POST /channels/{target}/messages/{msg}/pin` | Épinglage | `pin_message` | fait | phase 6 | `servers::members_are_moderated_with_a_reason` |
| `DELETE /channels/{target}/messages/{msg}/pin` | Épinglage | `unpin_message` | fait | phase 6 | `servers::members_are_moderated_with_a_reason` |
| `GET /channels/{target}/messages/{msg}` | Message cité hors de l'écran | `fetch_message` | fait | phase 6 | `hostile::i6_forged_authors_and_channels_are_refused` |
| `DELETE /channels/{target}/messages/{msg}` | Suppression | `delete_message` | fait | phase 6 | `messages::replies_mentions_edits_and_deletions` |
| `PATCH /channels/{target}/messages/{msg}` | Édition | `edit_message` | fait | phase 6 | `messages::replies_mentions_edits_and_deletions` |
| `DELETE /channels/{target}/messages/bulk` | Modération : suppression groupée | `bulk_delete_messages` | fait | phase 10 | `servers::members_are_moderated_with_a_reason` |
| `POST /channels/create` | Groupes | `create_group` | fait | phase 6 | `gateway::first_state_and_live_changes` |
| `PUT /channels/{group_id}/recipients/{member_id}` | Groupes | `add_group_member` | fait | phase 6 | `users::conversations_and_groups` |
| `DELETE /channels/{group_id}/recipients/{member_id}` | Groupes | `remove_group_member` | fait | phase 6 | `users::conversations_and_groups` |
| `POST /channels/{target}/join_call` | appels audio et vidéo hors de la v1 (LiveKit) | | hors périmètre | | |
| `PUT /channels/{target}/end_ring/{target_user}` | appels audio et vidéo hors de la v1 (LiveKit) | | hors périmètre | | |
| `PUT /channels/{target}/permissions/{role_id}` | Permissions d'un salon | `set_channel_role_permissions` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `PUT /channels/{target}/permissions/default` | Permissions d'un salon ou d'un groupe | `set_channel_default_permissions` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `PUT /channels/{target}/messages/{msg}/reactions/{emoji}` | Réactions | `add_reaction` | fait | phase 6 | `messages::reactions_and_pins` |
| `DELETE /channels/{target}/messages/{msg}/reactions/{emoji}` | Réactions | `remove_reaction` | fait | phase 6 | `messages::reactions_and_pins` |
| `DELETE /channels/{target}/messages/{msg}/reactions` | Modération des réactions | `clear_reactions` | fait | phase 10 | `servers::members_are_moderated_with_a_reason` |
| `GET /channels/{channel_id}/webhooks` | Gestion de serveur : webhooks | `fetch_webhooks` | fait | phase 10 | `servers::emojis_and_webhooks` |
| `POST /channels/{channel_id}/webhooks` | Gestion de serveur : webhooks | `create_webhook` | fait | phase 10 | `servers::emojis_and_webhooks` |
| `GET /channels/{target}/notifications` | Réglage des notifications | `fetch_channel_notifications` | fait | phase 10 | `servers::channels_are_managed` |
| `PUT /channels/{target}/notifications` | Réglage des notifications | `set_channel_notifications` | fait | phase 10 | `servers::channels_are_managed` |
| `POST /servers/create` | Serveurs | `create_server` | fait | phase 10 | `servers::server_is_edited_and_left` |
| `GET /servers/{target}` | Serveurs | `fetch_server` | fait | phase 6 | `servers::server_is_edited_and_left` |
| `DELETE /servers/{target}` | Quitter ou supprimer un serveur | `delete_or_leave_server` | fait | phase 6 | `servers::server_is_edited_and_left` |
| `PATCH /servers/{target}` | Gestion de serveur : nom, icône, catégories | `edit_server` | fait | phase 10 | `servers::server_is_edited_and_left` |
| `PUT /servers/{target}/ack` | Marquer un serveur comme lu | `ack_server` | fait | phase 6 | `servers::channels_are_managed` |
| `POST /servers/{server}/channels` | Gestion de serveur : salons | `create_server_channel` | fait | phase 10 | `servers::channels_are_managed` |
| `GET /servers/{target}/members` | Liste des membres | `fetch_members` | fait | phase 6 | `servers::members_are_moderated_with_a_reason` |
| `GET /servers/{server_id}/members/{member_id}` | Membres | `fetch_member` | fait | phase 6 | `servers::roles_and_permissions_match_the_server` |
| `DELETE /servers/{server_id}/members/{member_id}` | Modération : expulser | `kick_member` | fait | phase 10 | `servers::members_are_moderated_with_a_reason` |
| `PATCH /servers/{server_id}/members/{member_id}` | Surnom, rôles, exclusion temporaire | `edit_member` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `GET /servers/{target}/members_experimental_query` | route marquée expérimentale par le serveur ; la recherche se fait sur la liste locale des membres | | hors périmètre | | |
| `PUT /servers/{server}/bans/{target}` | Modération : bannir | `ban_member` | fait | phase 10 | `servers::members_are_moderated_with_a_reason` |
| `DELETE /servers/{server}/bans/{target}` | Modération : lever un bannissement | `unban_member` | fait | phase 10 | `servers::members_are_moderated_with_a_reason` |
| `GET /servers/{target}/bans` | Modération : liste des bannis | `fetch_bans` | fait | phase 10 | `servers::members_are_moderated_with_a_reason` |
| `GET /servers/{target}/invites` | Gestion des invitations | `fetch_server_invites` | fait | phase 10 | `servers::server_is_edited_and_left` |
| `POST /servers/{target}/roles` | Rôles | `create_role` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `GET /servers/{target}/roles/{role_id}` | Rôles | `fetch_role` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `DELETE /servers/{target}/roles/{role_id}` | Rôles | `delete_role` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `PATCH /servers/{target}/roles/{role_id}` | Rôles | `edit_role` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `PUT /servers/{target}/permissions/{role_id}` | Permissions d'un rôle | `set_server_role_permissions` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `PUT /servers/{target}/permissions/default` | Permissions par défaut | `set_server_default_permissions` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `GET /servers/{target}/emojis` | Emojis | `fetch_server_emojis` | fait | phase 6 | `servers::emojis_and_webhooks` |
| `PATCH /servers/{target}/roles/ranks` | Ordre des rôles | `edit_role_ranks` | fait | phase 10 | `servers::roles_and_permissions_match_the_server` |
| `GET /servers/{target}/audit_logs` | Journal d'audit | `fetch_audit_logs` | fait | phase 10 | `servers::members_are_moderated_with_a_reason` |
| `GET /servers/{server}/discover` | annuaire public (Discover) : demande de publication, à faire dans le client officiel | | hors périmètre | | |
| `PUT /servers/{server}/discover` | annuaire public (Discover) : demande de publication, à faire dans le client officiel | | hors périmètre | | |
| `DELETE /servers/{server}/discover` | annuaire public (Discover) : demande de publication, à faire dans le client officiel | | hors périmètre | | |
| `GET /servers/{target}/notifications` | Réglage des notifications | `fetch_server_notifications` | fait | phase 10 | `servers::channels_are_managed` |
| `PUT /servers/{target}/notifications` | Réglage des notifications | `set_server_notifications` | fait | phase 10 | `servers::channels_are_managed` |
| `GET /invites/{target}` | Invitations : aperçu | `fetch_invite` | fait | phase 6 | `servers::server_is_edited_and_left` |
| `POST /invites/{target}` | Invitations : rejoindre | `join_invite` | fait | phase 6 | `servers::server_is_edited_and_left` |
| `DELETE /invites/{target}` | Invitations : supprimer | `delete_invite` | fait | phase 10 | `servers::server_is_edited_and_left` |
| `GET /custom/emoji/{emoji_id}` | Emojis d'un autre serveur | `fetch_emoji` | fait | phase 6 | `servers::emojis_and_webhooks` |
| `PUT /custom/emoji/{emoji_id}` | Gestion de serveur : emojis | `create_emoji` | fait | phase 10 | `servers::emojis_and_webhooks` |
| `DELETE /custom/emoji/{emoji_id}` | Gestion de serveur : emojis | `delete_emoji` | fait | phase 10 | `servers::emojis_and_webhooks` |
| `PATCH /custom/emoji/{emoji_id}` | Gestion de serveur : emojis | `edit_emoji` | fait | phase 10 | `servers::emojis_and_webhooks` |
| `POST /safety/report` | Signalement | `report_content` | fait | phase 6 | `users::content_is_reported` |
| `POST /auth/account/create` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /auth/account/reverify` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `PUT /auth/account/delete` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /auth/account/delete` | suppression de compte : irréversible et confirmée par e-mail, client officiel | | hors périmètre | | |
| `GET /auth/account/` | Réglages du compte | `fetch_account` | fait | phase 10 | `account::account_details_change` |
| `POST /auth/account/disable` | désactivation de compte : client officiel | | hors périmètre | | |
| `PATCH /auth/account/change/password` | Réglages du compte | `change_password` | fait | phase 10 | `account::account_details_change` |
| `PATCH /auth/account/change/email` | Réglages du compte | `change_email` | fait | phase 10 | `account::account_details_change` |
| `POST /auth/account/verify/{code}` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /auth/account/reset_password` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `PATCH /auth/account/reset_password` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /auth/session/login` | Connexion, MFA | `Client::login, Client::login_mfa` | fait | phase 6 | `account::login_with_totp_and_with_a_recovery_code` |
| `POST /auth/session/logout` | Déconnexion | `logout` | fait | phase 6 | `account::login_without_second_factor` |
| `GET /auth/session/all` | Liste des sessions | `fetch_sessions` | fait | phase 6 | `account::login_without_second_factor` |
| `DELETE /auth/session/all` | Révocation des autres sessions | `revoke_other_sessions` | fait | phase 6 | `account::sessions_are_managed_with_a_ticket` |
| `DELETE /auth/session/{id}` | Révocation d'une session | `revoke_session` | fait | phase 6 | `account::sessions_are_managed_with_a_ticket` |
| `PATCH /auth/session/{id}` | Nom d'une session | `rename_session` | fait | phase 6 | `account::sessions_are_managed_with_a_ticket` |
| `PUT /auth/mfa/ticket` | Confirmation d'identité avant une action sensible | `create_mfa_ticket` | fait | phase 6 | `account::sessions_are_managed_with_a_ticket` |
| `GET /auth/mfa/` | Réglages de sécurité | `fetch_mfa_status` | fait | phase 10 | `account::second_factor_is_managed_from_the_client` |
| `POST /auth/mfa/recovery` | Codes de récupération | `fetch_recovery_codes` | fait | phase 10 | `account::second_factor_is_managed_from_the_client` |
| `PATCH /auth/mfa/recovery` | Codes de récupération | `regenerate_recovery_codes` | fait | phase 10 | `account::second_factor_is_managed_from_the_client` |
| `GET /auth/mfa/methods` | Réglages de sécurité | `fetch_mfa_methods` | fait | phase 10 | `account::second_factor_is_managed_from_the_client` |
| `PUT /auth/mfa/totp` | Activer le TOTP | `enable_totp` | fait | phase 10 | `account::login_with_totp_and_with_a_recovery_code` |
| `POST /auth/mfa/totp` | Activer le TOTP | `generate_totp_secret` | fait | phase 10 | `account::second_factor_is_managed_from_the_client` |
| `DELETE /auth/mfa/totp` | Désactiver le TOTP | `disable_totp` | fait | phase 10 | `account::second_factor_is_managed_from_the_client` |
| `GET /onboard/hello` | Compte sans nom : renvoi vers le client officiel | `needs_onboarding` | fait | phase 6 | `account::login_without_second_factor` |
| `POST /onboard/complete` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /policy/acknowledge` | Changement des conditions d'utilisation | `acknowledge_policy` | fait | phase 10 | `account::account_details_change` |
| `POST /push/subscribe` | Web Push passe par un service tiers : contraire à I10 | | hors périmètre | | |
| `POST /push/unsubscribe` | Web Push passe par un service tiers : contraire à I10 | | hors périmètre | | |
| `POST /sync/settings/fetch` | Ordre des serveurs, notifications | `fetch_settings` | fait | phase 10 | `account::shared_settings_are_read_back` |
| `POST /sync/settings/set` | Ordre des serveurs, notifications | `set_settings` | fait | phase 10 | `account::shared_settings_are_read_back` |
| `GET /sync/unreads` | Non-lus | `fetch_unreads` | fait | phase 6 | `account::shared_settings_are_read_back` |
| `DELETE /webhooks/{webhook_id}/{token}/{message_id}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `PATCH /webhooks/{webhook_id}/{token}/{message_id}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `GET /webhooks/{webhook_id}/{token}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `POST /webhooks/{webhook_id}/{token}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `DELETE /webhooks/{webhook_id}/{token}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `PATCH /webhooks/{webhook_id}/{token}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `GET /webhooks/{webhook_id}` | Gestion de serveur : webhooks | `fetch_webhook` | fait | phase 10 | `servers::emojis_and_webhooks` |
| `DELETE /webhooks/{webhook_id}` | Gestion de serveur : webhooks | `delete_webhook` | fait | phase 10 | `servers::emojis_and_webhooks` |
| `PATCH /webhooks/{webhook_id}` | Gestion de serveur : webhooks | `edit_webhook` | fait | phase 10 | `servers::emojis_and_webhooks` |
| `POST /webhooks/{webhook_id}/{token}/github` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |

## Services hors OpenAPI

| Service | Fonction | Client | État |
|---|---|---|---|
| WebSocket : `Authenticate`, `Ping`, `BeginTyping`, `EndTyping`, `Subscribe` | Événements, saisie, présence | `Gateway` | fait |
| WebSocket : événements reçus | Synchronisation | `events::ServerEvent`, `state::StoatState` | fait |
| Autumn : `POST /{tag}` | Envoi de fichiers avec progression et annulation | `upload_file` | fait |
| Autumn : `GET /{tag}/{id}`, `GET /{tag}/{id}/{nom}` | Relais des avatars, images et pièces jointes | `MediaClient` | fait |
| January : `GET /proxy` | Relais des images d'aperçu, conversations en clair seulement | `MediaClient::proxied` | fait |
| January : `GET /embed` | hors périmètre : le serveur crée lui-même les aperçus | | hors périmètre |
