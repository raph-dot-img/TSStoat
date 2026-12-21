# Couverture de l'API Stoat

Source : `docs/vendor/stoat/openapi.json`, version 0.16.0, 136 points d'API. 101 sont dans le périmètre. 35 sont hors périmètre.

- **Client** : fonction de `tss-stoat`. **État** : état dans `tss-stoat`.
- **Interface** : phase qui branche la fonction dans l'interface.
- Un test compare ce tableau, la spec figée et le code du client.

| Point d'API | Fonction, ou raison de l'exclusion | Client | État | Interface | Test |
|---|---|---|---|---|---|
| `GET /` | Découverte de l'instance et de ses limites | `instance::discover` | à faire (phase 4) | phase 6 |  |
| `GET /users/@me` | Profil du compte connecté | `fetch_self` | à faire (phase 4) | phase 6 |  |
| `GET /users/@me/entitlements` | abonnements payants de l'instance : aucun effet sur les fonctions de TSStoat | | hors périmètre | | |
| `GET /users/{target}` | Profils | `fetch_user` | à faire (phase 4) | phase 6 |  |
| `PATCH /users/{target}` | Statut, présence, nom affiché, avatar et profil | `edit_self` | à faire (phase 4) | phase 6 |  |
| `GET /users/{target}/flags` | Profils : compte suspendu ou supprimé | `fetch_user_flags` | à faire (phase 4) | phase 10 |  |
| `PATCH /users/@me/username` | Réglages du compte | `change_username` | à faire (phase 4) | phase 10 |  |
| `GET /users/{target}/default_avatar` | Avatar par défaut, par le relais | `MediaClient::default_avatar` | à faire (phase 4) | phase 6 |  |
| `GET /users/{target}/profile` | Profils | `fetch_profile` | à faire (phase 4) | phase 6 |  |
| `GET /users/dms` | Liste des messages privés | `fetch_dms` | à faire (phase 4) | phase 6 |  |
| `GET /users/{target}/dm` | Ouvrir un message privé (crée le salon : écriture au sens de I9) | `open_dm` | à faire (phase 4) | phase 6 |  |
| `GET /users/{target}/mutual` | Profils : amis et serveurs communs | `fetch_mutual` | à faire (phase 4) | phase 10 |  |
| `PUT /users/{target}/friend` | Amis : accepter ou demander | `accept_friend` | à faire (phase 4) | phase 6 |  |
| `DELETE /users/{target}/friend` | Amis : retirer, refuser, annuler | `remove_friend` | à faire (phase 4) | phase 6 |  |
| `PUT /users/{target}/block` | Blocage | `block_user` | à faire (phase 4) | phase 6 |  |
| `DELETE /users/{target}/block` | Déblocage | `unblock_user` | à faire (phase 4) | phase 6 |  |
| `POST /users/friend` | Amis : demande par nom#0000 | `send_friend_request` | à faire (phase 4) | phase 6 |  |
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
| `PUT /channels/{target}/ack/{message}` | Accusé de lecture | `ack_message` | à faire (phase 4) | phase 6 |  |
| `GET /channels/{target}` | Salons | `fetch_channel` | à faire (phase 4) | phase 6 |  |
| `DELETE /channels/{target}` | Fermer un MP, quitter un groupe, supprimer un salon | `delete_channel` | à faire (phase 4) | phase 6 |  |
| `PATCH /channels/{target}` | Réglages d'un salon ou d'un groupe | `edit_channel` | à faire (phase 4) | phase 10 |  |
| `GET /channels/{target}/members` | Membres d'un groupe | `fetch_group_members` | à faire (phase 4) | phase 6 |  |
| `POST /channels/{target}/invites` | Invitations | `create_invite` | à faire (phase 4) | phase 6 |  |
| `GET /channels/{target}/messages` | Historique et rattrapage | `fetch_messages` | à faire (phase 4) | phase 6 |  |
| `POST /channels/{target}/messages` | Envoi, réponse, mention, pièces jointes | `send_message` | à faire (phase 4) | phase 6 |  |
| `POST /channels/{target}/search` | Recherche, messages épinglés | `search_messages` | à faire (phase 4) | phase 6 |  |
| `POST /channels/{target}/messages/{msg}/pin` | Épinglage | `pin_message` | à faire (phase 4) | phase 6 |  |
| `DELETE /channels/{target}/messages/{msg}/pin` | Épinglage | `unpin_message` | à faire (phase 4) | phase 6 |  |
| `GET /channels/{target}/messages/{msg}` | Message cité hors de l'écran | `fetch_message` | à faire (phase 4) | phase 6 |  |
| `DELETE /channels/{target}/messages/{msg}` | Suppression | `delete_message` | à faire (phase 4) | phase 6 |  |
| `PATCH /channels/{target}/messages/{msg}` | Édition | `edit_message` | à faire (phase 4) | phase 6 |  |
| `DELETE /channels/{target}/messages/bulk` | Modération : suppression groupée | `bulk_delete_messages` | à faire (phase 4) | phase 10 |  |
| `POST /channels/create` | Groupes | `create_group` | à faire (phase 4) | phase 6 |  |
| `PUT /channels/{group_id}/recipients/{member_id}` | Groupes | `add_group_member` | à faire (phase 4) | phase 6 |  |
| `DELETE /channels/{group_id}/recipients/{member_id}` | Groupes | `remove_group_member` | à faire (phase 4) | phase 6 |  |
| `POST /channels/{target}/join_call` | appels audio et vidéo hors de la v1 (LiveKit) | | hors périmètre | | |
| `PUT /channels/{target}/end_ring/{target_user}` | appels audio et vidéo hors de la v1 (LiveKit) | | hors périmètre | | |
| `PUT /channels/{target}/permissions/{role_id}` | Permissions d'un salon | `set_channel_role_permissions` | à faire (phase 4) | phase 10 |  |
| `PUT /channels/{target}/permissions/default` | Permissions d'un salon ou d'un groupe | `set_channel_default_permissions` | à faire (phase 4) | phase 10 |  |
| `PUT /channels/{target}/messages/{msg}/reactions/{emoji}` | Réactions | `add_reaction` | à faire (phase 4) | phase 6 |  |
| `DELETE /channels/{target}/messages/{msg}/reactions/{emoji}` | Réactions | `remove_reaction` | à faire (phase 4) | phase 6 |  |
| `DELETE /channels/{target}/messages/{msg}/reactions` | Modération des réactions | `clear_reactions` | à faire (phase 4) | phase 10 |  |
| `GET /channels/{channel_id}/webhooks` | Gestion de serveur : webhooks | `fetch_webhooks` | à faire (phase 4) | phase 10 |  |
| `POST /channels/{channel_id}/webhooks` | Gestion de serveur : webhooks | `create_webhook` | à faire (phase 4) | phase 10 |  |
| `GET /channels/{target}/notifications` | Réglage des notifications | `fetch_channel_notifications` | à faire (phase 4) | phase 10 |  |
| `PUT /channels/{target}/notifications` | Réglage des notifications | `set_channel_notifications` | à faire (phase 4) | phase 10 |  |
| `POST /servers/create` | Serveurs | `create_server` | à faire (phase 4) | phase 10 |  |
| `GET /servers/{target}` | Serveurs | `fetch_server` | à faire (phase 4) | phase 6 |  |
| `DELETE /servers/{target}` | Quitter ou supprimer un serveur | `delete_or_leave_server` | à faire (phase 4) | phase 6 |  |
| `PATCH /servers/{target}` | Gestion de serveur : nom, icône, catégories | `edit_server` | à faire (phase 4) | phase 10 |  |
| `PUT /servers/{target}/ack` | Marquer un serveur comme lu | `ack_server` | à faire (phase 4) | phase 6 |  |
| `POST /servers/{server}/channels` | Gestion de serveur : salons | `create_server_channel` | à faire (phase 4) | phase 10 |  |
| `GET /servers/{target}/members` | Liste des membres | `fetch_members` | à faire (phase 4) | phase 6 |  |
| `GET /servers/{server_id}/members/{member_id}` | Membres | `fetch_member` | à faire (phase 4) | phase 6 |  |
| `DELETE /servers/{server_id}/members/{member_id}` | Modération : expulser | `kick_member` | à faire (phase 4) | phase 10 |  |
| `PATCH /servers/{server_id}/members/{member_id}` | Surnom, rôles, exclusion temporaire | `edit_member` | à faire (phase 4) | phase 10 |  |
| `GET /servers/{target}/members_experimental_query` | route marquée expérimentale par le serveur ; la recherche se fait sur la liste locale des membres | | hors périmètre | | |
| `PUT /servers/{server}/bans/{target}` | Modération : bannir | `ban_member` | à faire (phase 4) | phase 10 |  |
| `DELETE /servers/{server}/bans/{target}` | Modération : lever un bannissement | `unban_member` | à faire (phase 4) | phase 10 |  |
| `GET /servers/{target}/bans` | Modération : liste des bannis | `fetch_bans` | à faire (phase 4) | phase 10 |  |
| `GET /servers/{target}/invites` | Gestion des invitations | `fetch_server_invites` | à faire (phase 4) | phase 10 |  |
| `POST /servers/{target}/roles` | Rôles | `create_role` | à faire (phase 4) | phase 10 |  |
| `GET /servers/{target}/roles/{role_id}` | Rôles | `fetch_role` | à faire (phase 4) | phase 10 |  |
| `DELETE /servers/{target}/roles/{role_id}` | Rôles | `delete_role` | à faire (phase 4) | phase 10 |  |
| `PATCH /servers/{target}/roles/{role_id}` | Rôles | `edit_role` | à faire (phase 4) | phase 10 |  |
| `PUT /servers/{target}/permissions/{role_id}` | Permissions d'un rôle | `set_server_role_permissions` | à faire (phase 4) | phase 10 |  |
| `PUT /servers/{target}/permissions/default` | Permissions par défaut | `set_server_default_permissions` | à faire (phase 4) | phase 10 |  |
| `GET /servers/{target}/emojis` | Emojis | `fetch_server_emojis` | à faire (phase 4) | phase 6 |  |
| `PATCH /servers/{target}/roles/ranks` | Ordre des rôles | `edit_role_ranks` | à faire (phase 4) | phase 10 |  |
| `GET /servers/{target}/audit_logs` | Journal d'audit | `fetch_audit_logs` | à faire (phase 4) | phase 10 |  |
| `GET /servers/{server}/discover` | annuaire public (Discover) : demande de publication, à faire dans le client officiel | | hors périmètre | | |
| `PUT /servers/{server}/discover` | annuaire public (Discover) : demande de publication, à faire dans le client officiel | | hors périmètre | | |
| `DELETE /servers/{server}/discover` | annuaire public (Discover) : demande de publication, à faire dans le client officiel | | hors périmètre | | |
| `GET /servers/{target}/notifications` | Réglage des notifications | `fetch_server_notifications` | à faire (phase 4) | phase 10 |  |
| `PUT /servers/{target}/notifications` | Réglage des notifications | `set_server_notifications` | à faire (phase 4) | phase 10 |  |
| `GET /invites/{target}` | Invitations : aperçu | `fetch_invite` | à faire (phase 4) | phase 6 |  |
| `POST /invites/{target}` | Invitations : rejoindre | `join_invite` | à faire (phase 4) | phase 6 |  |
| `DELETE /invites/{target}` | Invitations : supprimer | `delete_invite` | à faire (phase 4) | phase 10 |  |
| `GET /custom/emoji/{emoji_id}` | Emojis d'un autre serveur | `fetch_emoji` | à faire (phase 4) | phase 6 |  |
| `PUT /custom/emoji/{emoji_id}` | Gestion de serveur : emojis | `create_emoji` | à faire (phase 4) | phase 10 |  |
| `DELETE /custom/emoji/{emoji_id}` | Gestion de serveur : emojis | `delete_emoji` | à faire (phase 4) | phase 10 |  |
| `PATCH /custom/emoji/{emoji_id}` | Gestion de serveur : emojis | `edit_emoji` | à faire (phase 4) | phase 10 |  |
| `POST /safety/report` | Signalement | `report_content` | à faire (phase 4) | phase 6 |  |
| `POST /auth/account/create` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /auth/account/reverify` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `PUT /auth/account/delete` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /auth/account/delete` | suppression de compte : irréversible et confirmée par e-mail, client officiel | | hors périmètre | | |
| `GET /auth/account/` | Réglages du compte | `fetch_account` | à faire (phase 4) | phase 10 |  |
| `POST /auth/account/disable` | désactivation de compte : client officiel | | hors périmètre | | |
| `PATCH /auth/account/change/password` | Réglages du compte | `change_password` | à faire (phase 4) | phase 10 |  |
| `PATCH /auth/account/change/email` | Réglages du compte | `change_email` | à faire (phase 4) | phase 10 |  |
| `POST /auth/account/verify/{code}` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /auth/account/reset_password` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `PATCH /auth/account/reset_password` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /auth/session/login` | Connexion, MFA | `Client::login, Client::login_mfa` | à faire (phase 4) | phase 6 |  |
| `POST /auth/session/logout` | Déconnexion | `logout` | à faire (phase 4) | phase 6 |  |
| `GET /auth/session/all` | Liste des sessions | `fetch_sessions` | à faire (phase 4) | phase 6 |  |
| `DELETE /auth/session/all` | Révocation des autres sessions | `revoke_other_sessions` | à faire (phase 4) | phase 6 |  |
| `DELETE /auth/session/{id}` | Révocation d'une session | `revoke_session` | à faire (phase 4) | phase 6 |  |
| `PATCH /auth/session/{id}` | Nom d'une session | `rename_session` | à faire (phase 4) | phase 6 |  |
| `PUT /auth/mfa/ticket` | Confirmation d'identité avant une action sensible | `create_mfa_ticket` | à faire (phase 4) | phase 6 |  |
| `GET /auth/mfa/` | Réglages de sécurité | `fetch_mfa_status` | à faire (phase 4) | phase 10 |  |
| `POST /auth/mfa/recovery` | Codes de récupération | `fetch_recovery_codes` | à faire (phase 4) | phase 10 |  |
| `PATCH /auth/mfa/recovery` | Codes de récupération | `regenerate_recovery_codes` | à faire (phase 4) | phase 10 |  |
| `GET /auth/mfa/methods` | Réglages de sécurité | `fetch_mfa_methods` | à faire (phase 4) | phase 10 |  |
| `PUT /auth/mfa/totp` | Activer le TOTP | `enable_totp` | à faire (phase 4) | phase 10 |  |
| `POST /auth/mfa/totp` | Activer le TOTP | `generate_totp_secret` | à faire (phase 4) | phase 10 |  |
| `DELETE /auth/mfa/totp` | Désactiver le TOTP | `disable_totp` | à faire (phase 4) | phase 10 |  |
| `GET /onboard/hello` | Compte sans nom : renvoi vers le client officiel | `needs_onboarding` | à faire (phase 4) | phase 6 |  |
| `POST /onboard/complete` | création et récupération de compte, CAPTCHA : client officiel | | hors périmètre | | |
| `POST /policy/acknowledge` | Changement des conditions d'utilisation | `acknowledge_policy` | à faire (phase 4) | phase 10 |  |
| `POST /push/subscribe` | Web Push passe par un service tiers : contraire à I10 | | hors périmètre | | |
| `POST /push/unsubscribe` | Web Push passe par un service tiers : contraire à I10 | | hors périmètre | | |
| `POST /sync/settings/fetch` | Ordre des serveurs, notifications | `fetch_settings` | à faire (phase 4) | phase 10 |  |
| `POST /sync/settings/set` | Ordre des serveurs, notifications | `set_settings` | à faire (phase 4) | phase 10 |  |
| `GET /sync/unreads` | Non-lus | `fetch_unreads` | à faire (phase 4) | phase 6 |  |
| `DELETE /webhooks/{webhook_id}/{token}/{message_id}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `PATCH /webhooks/{webhook_id}/{token}/{message_id}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `GET /webhooks/{webhook_id}/{token}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `POST /webhooks/{webhook_id}/{token}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `DELETE /webhooks/{webhook_id}/{token}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `PATCH /webhooks/{webhook_id}/{token}` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |
| `GET /webhooks/{webhook_id}` | Gestion de serveur : webhooks | `fetch_webhook` | à faire (phase 4) | phase 10 |  |
| `DELETE /webhooks/{webhook_id}` | Gestion de serveur : webhooks | `delete_webhook` | à faire (phase 4) | phase 10 |  |
| `PATCH /webhooks/{webhook_id}` | Gestion de serveur : webhooks | `edit_webhook` | à faire (phase 4) | phase 10 |  |
| `POST /webhooks/{webhook_id}/{token}/github` | accès par jeton de webhook : destiné à des services externes, pas à un compte | | hors périmètre | | |

## Services hors OpenAPI

| Service | Fonction | Client | État |
|---|---|---|---|
| WebSocket : `Authenticate`, `Ping`, `BeginTyping`, `EndTyping`, `Subscribe` | Événements, saisie, présence | `Gateway` | à faire (phase 4) |
| WebSocket : événements reçus | Synchronisation | `events::ServerEvent`, `state::StoatState` | à faire (phase 4) |
| Autumn : `POST /{tag}` | Envoi de fichiers avec progression et annulation | `upload_file` | à faire (phase 4) |
| Autumn : `GET /{tag}/{id}`, `GET /{tag}/{id}/{nom}` | Relais des avatars, images et pièces jointes | `MediaClient` | à faire (phase 4) |
| January : `GET /proxy` | Relais des images d'aperçu, conversations en clair seulement | `MediaClient::proxied` | à faire (phase 4) |
| January : `GET /embed` | hors périmètre : le serveur crée lui-même les aperçus | | hors périmètre |
