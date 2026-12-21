# Recherche : Stoat (phase 0)

Date : 21 décembre 2026.

Sources lues :

| Source | Version ou commit |
|---|---|
| Production : `https://api.stoat.chat/` et `https://stoat.chat/api/openapi.json` | 0.16.6, lue le 21 décembre 2026 |
| Serveur `stoatchat/stoatchat`, étiquette `v0.16.6` | `f54341ae4d5b9b4414543a2cbdd55f26b4a26ffe` (11 décembre 2026) |
| Serveur, branche de développement | `442669ac82d2e661c1c19611c4441575836be29b` (18 décembre 2026) |
| Charte et conditions, `stoat.chat` | versions du 11 février 2025 et du 30 juin 2026 |
| Documentation : `docs/` du dépôt serveur | même commit que le serveur |
| Client officiel `stoatchat/for-web` | `8470299be770289ac9ebb59be2bf7536c6992ae8` |
| SDK `stoatchat/javascript-client-sdk` | `869f60b5e3daf484e7bd4266f401f63bb761c54d` |

Les chemins cités sont relatifs au dépôt serveur. Le code de `v0.16.6` fait foi. La branche de développement est en avance sur la production, même si elle affiche le numéro 0.16.0.

## 1. Confirmé en ligne

- **`GET https://api.stoat.chat/`** annonce la version 0.16.6. Fichiers : `https://cdn.stoatusercontent.com`. Proxy : `https://proxy.stoatusercontent.com`. Événements : `wss://events.stoat.chat`. Captcha et vérification de l'e-mail : actifs.
- **Limites en service** : 2 000 pour un message, 5 pièces jointes, 100 membres par groupe, 20 000 000 octets par requête. Un compte de moins de 72 h a 50 serveurs et 5 demandes d'ami. Les autres ont 100 serveurs et 10 demandes.
- **OpenAPI** : 131 points d'API. `docs/vendor/stoat/openapi.json` est la copie exacte de ce fichier.
- **Activité automatique (base de I9)**, charte de la communauté : « Automated activity from user accounts that is performed without explicit, manual initiation by the account holder is forbidden. » La charte interdit aussi la collecte automatique de messages, de membres et de profils sans permission.
- **Conditions d'utilisation** : une recherche par mots-clés n'a trouvé aucune clause sur les clients tiers ni sur le chiffrement. Ce n'est pas un avis juridique.

La branche de développement ajoute des points qui n'existent pas en production : réglage des notifications par salon et par serveur, `GET /users/@me/entitlements`, compte système officiel, débits configurables. TSStoat ne les utilise pas.

**Notifications.** En production, le client officiel garde ces réglages dans les réglages synchronisés, clé `notifications` : `{server, channel, server_mutes, channel_mutes}`. Une valeur est `all`, `mention` ou `none`. Un silence est `{until?: millisecondes}` (`for-web`, `NotificationOptions.ts`). TSStoat y accède avec `fetch_settings` et `set_settings`.

## 2. Faits de la section 3, contrôlés

| Fait de la spec | Résultat | Source |
|---|---|---|
| API `https://api.stoat.chat`, événements `wss://events.stoat.chat` | Confirmé par la documentation | `docs/docs/developers/endpoints.md` |
| `GET /` donne la configuration | Confirmé. `features.autumn.url` : fichiers. `features.january.url` : proxy. `ws` : événements. `features.limits` : limites | `crates/delta/src/routes/root.rs` |
| En-tête `X-Session-Token`, MFA possible | Confirmé | `docs/docs/developers/api/authentication.md`, `routes/session/login.rs` |
| WebSocket `version=1`, `json` ou `msgpack` | Confirmé | `crates/bonfire/src/config.rs` |
| Jeton dans la trame `Authenticate` | Confirmé. Le SDK officiel met le jeton dans l'URL. TSStoat ne le fait pas | `crates/bonfire/src/websocket.rs` |
| Ping toutes les 10 à 30 s | Confirmé par la documentation. Le SDK officiel utilise 30 s et attend le Pong 10 s | `events/establishing.md`, SDK `EventClient.ts` |
| 2 000 caractères par message | **Inexact : 2 000 octets UTF-8.** Le serveur utilise `len()`. Les descriptions d'embeds comptent aussi | `Message::validate_sum` |
| 5 pièces jointes, 20 Mo, 100 membres | Confirmé : valeurs par défaut, 20 000 000 octets | `crates/core/config/Revolt.toml` |
| Fenêtre de débit de 10 s | Confirmé en 0.16.6. La branche de développement rend la fenêtre configurable. Le client lit la fenêtre dans les en-têtes, donc il accepte les deux | `crates/core/ratelimits/src/ratelimiter.rs` |
| 429 avec `retry_after` en millisecondes | Confirmé, avec une exception : `InSlowmode.retry_after` est en secondes | `ratelimits/src/rocket.rs`, `message_send.rs` |
| Pas d'E2EE, pas de serveur de clés | Confirmé : aucune route de ce type dans l'OpenAPI | `docs/vendor/stoat/openapi.json` |
| Un client personnalisé doit avertir des risques | Confirmé : « In regards to custom clients, provide a warning of any potential risks or clear it with us » | `docs/docs/faq.md` |

## 3. Écarts entre la documentation et le code

- **Trame `Error` du WebSocket.** La documentation montre `{"type":"Error","error":"…"}`. Le code envoie `{"type":"Error","data":{"type":"InvalidSession"}}`. TSStoat accepte les deux.
- **`ready=user_settings[clé]`.** Le code compare le texte entier à `user_settings`. La forme avec une clé n'est donc jamais reconnue. TSStoat utilise `POST /sync/settings/fetch`.
- **`user_settings` dans `Ready`** est un objet `{clé: [horodatage, texte]}`, pas un tableau.
- **`UserRelationship`** ne contient pas `status`. L'état est dans `user.relationship`.
- **Événements non documentés** : `BulkMessageDelete`, `ServerRoleRanksUpdate`, `UserSettingsUpdate`, `UserSlowmodes`, `Webhook*`, `Voice*`, `ReportCreate`.
- **`channel_unreads`** arrive dans `Ready` seulement sur demande. Dès qu'un paramètre `ready` existe, tous les champs non cités disparaissent.

## 4. Débits par défaut

Source : `crates/delta/src/util/ratelimits.rs` en 0.16.6. Chaque fenêtre dure 10 s. Ces valeurs vont changer avec la prochaine version : l'envoi de messages passera par exemple à 7 appels en 7 s.

| Compartiment | Appels |
|---|---|
| `users` | 20 |
| `users` en PATCH, par cible | 2 |
| `users/<id>/default_avatar` | 255 |
| `POST` de `channels/<id>/messages` | 10 |
| `channels/<id>` | 15 |
| `servers/<id>`, modération comprise | 5 |
| `auth` | 15 |
| `auth` en DELETE | 255 |
| `safety/report` | 3 |
| autre | 20 |
| envoi de fichier (Autumn) | 10 |

Un appel refusé par la limite n'est jamais exécuté. Un nouvel essai est donc sûr.

## 5. Faits qui changent la conception

1. **Une édition ne peut pas changer les pièces jointes.** `DataEditMessage` contient `content` et `embeds` seulement. Une édition chiffrée au format long ne peut pas remplacer le message d'origine.
2. **Le nonce ne suffit pas contre les doublons.** Le serveur garde les 1 000 derniers nonces dans la mémoire d'un processus. Un doublon renvoie `InvalidOperation` (400). Le nonce est enregistré avec le message : après une coupure, il faut relire l'historique et chercher le nonce.
3. **Une pièce jointe sert une seule fois.** Elle doit venir du même compte. Un fichier non attaché répond 404.
4. **Un fichier est public pour qui connaît son URL.** Autumn ne demande aucun jeton en lecture.
5. **Autumn réencode les images** JPEG, PNG, AVIF et TIFF pour retirer l'EXIF. Un fichier age n'est pas reconnu comme image. Il reste intact.
6. **`body_limit_size` vaut 20 000 000 octets** et couvre toute la requête multipart. Un fichier de 20 000 000 octets exactement échoue donc. Il faut une marge.
7. **`GET /users/{id}/dm` crée le salon** s'il n'existe pas. C'est une écriture au sens de I9.
8. **Un message privé demande d'être amis.** Sinon, le salon est en lecture seule (`calculate_user_permissions`).
9. **Révoquer une session demande un ticket MFA** (`X-MFA-Ticket`), même sans MFA active. Le mot de passe sert alors de preuve.
10. **Supprimer un serveur ne demande pas de ticket** en 0.16.6. La prochaine version en demandera un au propriétaire, si la MFA est active.
11. **Connexion** : un compte sans MFA reçoit `Success`. Avec MFA, il reçoit `MFA` et un ticket. Après 3 codes TOTP faux, le ticket est supprimé.
12. **Les invitations peuvent contenir un code** qui est l'ID du serveur, pour un serveur public.
13. **La limite de longueur dépend de l'âge du compte** (`new_user` pendant `new_user_hours`, puis `default`). TSStoat prend la limite du compte, calculée avec la date de son ULID.
14. **Un champ `clear`** accompagne les événements de mise à jour. Le serveur applique `data`, puis efface les champs de `clear`. TSStoat garde cet ordre.
15. **Un nouveau compte (moins de 12 h)** ne peut pas mentionner sur un serveur public.
16. **La spec OpenAPI se trompe sur `GET /servers/{id}?include_channels=true`.** Elle annonce une liste d'ID. Le code envoie des objets `Channel` (`models/src/v0/servers.rs`). Le champ `channels` est même écrit deux fois dans le JSON : les ID, puis les objets. Le client garde le dernier. Le serveur simulé corrige la spec sur ce seul point.
17. **`GET /` contient `stoat` et `revolt`**, avec la même version. Le client lit les deux noms.

## 6. Bibliothèques Rust communautaires

Critère de la spec : maintenue, compte utilisateur, audit des dépendances.

| Bibliothèque | Version, date | Compte utilisateur | Verdict |
|---|---|---|---|
| [`stoat-rs`](https://github.com/zomatree/rust-stoat-sdk) | 0.2.5, dernier commit du 20 juillet 2026 | Oui, par `X-Session-Token` ; aucune connexion ni MFA | Refusée. `native-tls` tire OpenSSL sous Linux. Dépend de `revolt-database` et, par défaut, de LiveKit |
| [`kaho`](https://github.com/reinacchi/kaho) | 0.0.5, 26 septembre 2026 | Points d'API MFA nommés | Refusée. Version 0.0.x, un seul auteur, aucune borne sur les réponses |
| [`mutiny-rs`](https://github.com/arsabutispik/mutiny-rs) | 0.5.1, 12 décembre 2025 | Non : `x-bot-token` seulement | Refusée. `native-tls`, inactive depuis un an |
| `rive`, `revolt-rs`, `ruvolt`, `ataraxia`, `revolt_api`, `reywen` | 2022 à 2024 (`rive-http` : février 2026) | Variable | Refusées. API Revolt ancienne |
| [`revolt-models`](https://github.com/stoatchat/stoatchat) (officiel) | 0.16.6, 11 décembre 2026, MIT | Types seulement | Refusée. Énumérations fermées : une valeur nouvelle du serveur ferait échouer l'analyse. Tire `revolt-config` |

Décision : client maison, avec des types tolérants aux valeurs inconnues. Des tests comparent ces types et chaque route avec la spec figée. Voir `docs/adr/0100-stoat-client.md`.
