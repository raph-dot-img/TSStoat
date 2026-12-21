# TSStoat : spécification et mission

## 1. Mission

Développe **TSStoat** (« Truly Safe Stoat ») de A à Z, dans ce dépôt, de manière autonome.

TSStoat est un client non officiel pour Stoat (ex-Revolt). C'est un binaire unique, écrit en Rust. L'utilisateur lance le binaire. Le binaire ouvre une interface web locale protégée. L'interface envoie des ordres. Le binaire exécute toutes les actions : réseau, cryptographie, stockage.

TSStoat ajoute le chiffrement de bout en bout (E2EE) avec trois outils :

- **libsignal** pour les messages ;
- **age** pour les fichiers, le coffre local et les sauvegardes ;
- **minisign** pour les signatures d'identité, de sauvegarde et de release.

TSStoat parle aussi en clair avec les personnes qui utilisent un autre client Stoat.

Sois ambitieux : je veux un client complet et utilisable au quotidien, pas une démo. La sécurité passe avant les fonctions. Les fonctions passent avant l'esthétique.

## 2. Méthode de travail

1. Lis ce fichier en entier. Il fait autorité.
2. Fais la phase 0 (section 14) avant d'écrire du code produit.
3. Crée `PROGRESS.md`. Note la phase en cours, les critères validés avec leur preuve, et la prochaine action. Mets-le à jour à chaque commit. Relis `SPEC.md` et `PROGRESS.md` après chaque reprise ou compaction.
4. Crée un `CLAUDE.md` court : commandes de vérification, pièges, décisions invisibles dans le code.
5. Avance phase par phase. Ne commence pas une phase si `cargo xtask verify` échoue.
6. Fais un commit local par unité logique. Ne pousse rien. Ne publie rien.
7. Consigne chaque décision d'architecture dans `docs/adr/`.
8. À la fin des phases 3, 5, 7 et 11, fais relire le code par un sous-agent qui n'a pas vu son écriture. Donne-lui cette spec et le diff. Demande seulement les écarts qui touchent la sécurité ou l'exactitude. Corrige-les, avec un test de non-régression.

### Autonomie

- Ne me pose pas de question si un choix raisonnable existe. Choisis, écris un ADR, continue.
- Si une API réelle contredit cette spec, l'API réelle gagne pour les détails techniques. Les invariants de la section 4 gagnent toujours.
- Si un point est bloqué, note-le dans `docs/BLOCKERS.md` avec ce que tu as essayé. Continue sur le reste.
- Si un invariant est impossible à tenir, désactive la fonction concernée. N'affaiblis jamais l'invariant en silence.

### Interdits pendant le développement

- Aucun `todo!()`, `unimplemented!()`, bouton sans effet ou fausse réponse dans le code livré.
- Aucun test supprimé, ignoré ou affaibli pour obtenir un résultat vert.
- Aucun test contre l'instance de production `stoat.chat`. Ne crée aucun compte. Utilise le serveur simulé (section 12) ou une instance auto-hébergée locale. La lecture de la documentation publique et du code source est permise.
- Aucune clé, aucun jeton et aucun mot de passe réel dans le dépôt.
- Aucune affirmation « ça marche » sans la commande et sa sortie.

## 3. Faits vérifiés et points à revérifier

Ces faits datent de fin 2026. Revérifie-les en phase 0. Écris le résultat dans `docs/research.md`, avec les liens et les versions ou commits exacts.

### Stoat

- API : `https://api.stoat.chat`. Événements : `wss://events.stoat.chat`. Documentation : `https://developers.stoat.chat`.
- `GET /` à la racine de l'API donne la configuration de l'instance (WebSocket, fichiers, proxy, limites). Utilise cette découverte. Ne code aucune URL de service en dur, sauf l'API par défaut.
- Spec OpenAPI : probablement `https://stoat.chat/api/openapi.json`. Code serveur : `github.com/stoatchat/stoatchat`. En cas de doute, le code serveur fait foi. Fige une copie de la spec dans le dépôt.
- Jeton utilisateur : en-tête `X-Session-Token`. La connexion peut demander un MFA.
- WebSocket : `version=1`, format `json` ou `msgpack`, Ping toutes les 10 à 30 s. Envoie le jeton dans la trame `Authenticate`, jamais dans l'URL.
- Limites constatées : 2 000 caractères par message, 5 pièces jointes, 20 Mo par pièce jointe, 100 membres par groupe. Lis toujours les limites réelles de l'instance.
- Limitation de débit : fenêtre fixe de 10 s, en-têtes `X-RateLimit-*`, réponse 429 avec `retry_after` en millisecondes.
- Stoat n'offre pas d'E2EE ni de serveur de clés. TSStoat doit donc transporter les clés dans des messages normaux.
- **La charte interdit l'activité automatique d'un compte utilisateur sans action manuelle explicite du titulaire.** Cette règle structure le protocole (invariant I9).
- La charte interdit aussi l'usage abusif des ressources du serveur. Reste sobre en requêtes et en fichiers.

### libsignal

- Dépôt : `github.com/signalapp/libsignal`. Crate : `libsignal-protocol`. Licence : AGPL-3.0-only.
- Signal ne supporte pas l'usage externe. L'API change sans préavis. Fige un tag exact, et isole libsignal dans un seul crate.
- Le crate n'est pas une dépendance crates.io normale. Utilise une dépendance git avec `tag`. Recopie les sections `[patch.crates-io]` nécessaires (BoringSSL). Un patch du workspace amont ne se propage pas.
- Outils de build : Clang, libclang, CMake, protoc. Le tag impose une version de Rust minimale : aligne `rust-toolchain.toml`.
- Éléments attendus : `process_prekey_bundle`, `message_encrypt`, `message_decrypt`, `group_encrypt`, `group_decrypt`, `SenderKeyDistributionMessage`, `Fingerprint`, les traits de store, PQXDH avec Kyber, et le ratchet post-quantique (SPQR). Lis leurs signatures dans le tag choisi. Ne les devine pas.
- **Piège probable** : les futures des stores ne sont pas `Send`. Place toute la cryptographie dans un acteur dédié, sur un thread avec un runtime `current_thread`.
- **Piège probable** : libsignal lie BoringSSL. Une seconde libssl liée statiquement (OpenSSL via SQLCipher, libwebrtc) peut créer des conflits de symboles. N'ajoute ni OpenSSL ni SQLCipher.

### age et minisign

- `age` : crate de str4d (projet rage). Vérifie la dernière version, ses avis de sécurité, et l'état du support post-quantique natif. N'utilise pas de fork.
- `minisign` : crate de jedisct1, pour signer et vérifier. `minisign-verify` suffit pour vérifier seulement.
- **Utilise minisign 2 avec SLH-DSA-SHA2-128s (post-quantique) partout** : comptes, sauvegardes et releases. Versions constatées en décembre 2026 : `minisign` 0.11.0 et `minisign-verify` 0.3.2. Ces versions sont récentes : lis leur code et leurs avis de sécurité en phase 0.
- Refuse les clés et signatures Ed25519 de minisign. Aucun repli silencieux vers cet algorithme.
- Les signatures portent l'extension `.minisig2`. L'outil officiel `minisign` 2.0 ou plus récent doit les vérifier. Les versions 0.12 et antérieures ne le peuvent pas.
- Une signature SLH-DSA pèse environ 8 Ko. Elle ne tient pas dans un message Stoat : utilise le format long. Fais la signature hors du thread asynchrone, car elle est plus lente qu'Ed25519.
- Utilise ces bibliothèques dans le processus. Ne lance pas de commandes externes.

## 4. Invariants de sécurité

Ces règles n'ont pas d'exception. Chacune a au moins un test nommé avec son numéro (par exemple `i3_never_sends_plaintext_in_encrypted_conversation`).

- **I1. Aucune cryptographie maison.** Compose les bibliothèques existantes. N'écris ni primitive, ni ratchet, ni échange de clés.
- **I2. Les secrets restent dans le binaire.** Le navigateur ne reçoit jamais une clé privée, un état de session ou le jeton Stoat. Seule exception : la phrase secrète que l'utilisateur tape lui-même dans l'interface.
- **I3. Pas de repli en clair.** Une conversation chiffrée le reste. Si le chiffrement échoue, l'envoi échoue. Aucun chemin de code n'envoie alors du texte clair.
- **I4. L'état est toujours visible.** L'interface montre, près de la zone de saisie, si le prochain message part chiffré ou en clair.
- **I5. Un changement de clé bloque l'envoi.** L'envoi reprend après une confirmation explicite.
- **I6. Le serveur Stoat est hostile.** Valide tout ce qu'il envoie : auteur, canal, membres, ordre, taille, type.
- **I7. Rien de sensible au repos en clair.** Cela inclut la base, les fichiers temporaires, les journaux et les rapports d'erreur.
- **I8. Une clé de message ne sert qu'une fois.** Enregistre l'état du ratchet avant l'envoi réseau. Un nouvel essai renvoie le même chiffré, jamais un nouveau chiffrement avec un ancien état.
- **I9. Une action humaine précède chaque écriture sur Stoat.** Offre de clés, acceptation, renouvellement, réaction : chaque publication part d'un clic. Le binaire peut recevoir, déchiffrer, se reconnecter et finir un envoi demandé. Il ne répond jamais seul.
- **I10. Aucune télémétrie.** Le binaire contacte seulement l'instance Stoat choisie. Seule exception : la vérification manuelle des mises à jour.
- **I11. `#![forbid(unsafe_code)]`** dans tous nos crates.
- **I12. Honnêteté.** L'interface et la documentation n'annoncent aucune protection qui n'existe pas.

## 5. Modèle de menace

Écris `docs/THREAT_MODEL.md` en phase 1.

**Adversaires couverts :**

- l'instance Stoat, passive ou active (lecture, modification, rejeu, suppression, faux membres) ;
- un observateur du réseau, y compris s'il stocke le trafic pour une attaque quantique future ;
- un site web malveillant ouvert dans le même navigateur ;
- un autre utilisateur de la même machine ;
- un voleur du disque, machine éteinte ou coffre verrouillé ;
- un correspondant qui envoie des données malformées ou hostiles.

**Limites à écrire clairement, dans la documentation et l'aide de l'interface :**

- Stoat voit toujours les métadonnées : qui parle à qui, quand, taille approchée, membres des groupes.
- La première prise de contact est du type TOFU. Une instance active peut s'interposer tant que les personnes n'ont pas comparé leur numéro de sécurité par un autre moyen. Une signature minisign reçue par Stoat ne règle pas ce problème seule.
- Une machine compromise, une extension de navigateur malveillante ou un correspondant qui copie les messages ne sont pas couverts.
- Les salons de serveur et les conversations en clair ne sont pas protégés.
- Le logiciel n'a pas d'audit externe.

## 6. Architecture

Workspace Cargo :

| Crate | Rôle |
|---|---|
| `tsstoat` | Binaire, CLI, cycle de vie, assemblage |
| `tss-core` | Logique métier, machines à états, outbox, synchronisation |
| `tss-crypto` | Seul crate qui dépend de libsignal, age et minisign |
| `tss-wire` | Formats Protobuf versionnés, analyse stricte et bornée |
| `tss-store` | Coffre et base locale chiffrée |
| `tss-stoat` | Client REST, WebSocket et fichiers de Stoat |
| `tss-web` | Serveur HTTP local, API interne, fichiers embarqués |
| `tss-ui` | Interface en Rust, compilée en WebAssembly |
| `tss-ipc` | Types partagés entre `tss-web` et `tss-ui` |
| `tss-mock` | Serveur Stoat simulé, pour les tests seulement |
| `xtask` | Construction, vérification, release |

Choix par défaut. Tu peux les changer avec un ADR argumenté :

- Asynchrone : `tokio`. Serveur local : `axum`. Client HTTP : `reqwest` avec `rustls`, sans OpenSSL.
- Interface : **Leptos en rendu client (CSR)**. Toute l'application reste en Rust, sans npm dans le produit. Les fichiers sont embarqués dans le binaire.
- Base : SQLite (`rusqlite`, version embarquée), avec chiffrement applicatif des enregistrements.
- Client Stoat : code maison, typé depuis OpenAPI. Évalue d'abord les bibliothèques Rust communautaires. Garde-en une seulement si elle est maintenue, couvre les comptes utilisateur et passe l'audit des dépendances.
- Erreurs : `thiserror` dans les bibliothèques. Aucun `unwrap()` ou `expect()` sur une donnée externe.

Règle de dépendance : `tss-crypto` ne connaît pas Stoat. `tss-stoat` ne connaît pas la cryptographie. `tss-core` les relie.

Rends l'état de confidentialité impossible à confondre dans les types. Par exemple, `PlaintextOutbound` et `SealedOutbound` sont deux types distincts. Seule la politique de conversation de `tss-core` peut produire un `PlaintextOutbound`.

## 7. Protocole cryptographique

Écris `docs/PROTOCOL.md` avant le code. Le document doit permettre une implémentation indépendante.

### 7.1 Clés d'un compte

- Une **clé d'identité libsignal**, commune aux appareils du compte. C'est le modèle de Signal.
- Une **clé de signature minisign 2 (SLH-DSA)**, propre au compte et créée par TSStoat. Elle est distincte de la clé de release du mainteneur.
- Un **identifiant d'appareil** par installation, avec ses prekeys et ses sessions.

Le **document d'identité** contient : version, hôte de l'instance, ID utilisateur Stoat, clé d'identité libsignal, clé publique minisign, liste des appareils, compteur croissant, date.

- La clé minisign signe le document.
- La clé d'identité libsignal signe la clé publique minisign.
- Le lien est donc mutuel. La vérification du numéro de sécurité couvre alors les deux clés.
- Refuse un document si l'hôte ou l'ID utilisateur ne correspond pas à l'auteur Stoat. Refuse un compteur en baisse.

Préfixe toute donnée signée avec un contexte unique (`TSStoat/v1/identity`, `TSStoat/v1/backup`, etc.). Vérifie la signature sur les octets reçus, avant de les décoder. Ne resérialise pas pour vérifier.

### 7.2 Échange de clés en message privé

Stoat n'a pas de serveur de clés. Les clés passent donc dans la conversation :

1. Alice clique sur « Activer le chiffrement ». TSStoat publie une **offre** : document d'identité et prekey bundle réservé à Bob. Le bundle contient une prekey signée, une prekey à usage unique et une prekey Kyber à usage unique.
2. Le message Stoat contient une phrase lisible pour un client normal. Exemple : « 🔒 Je propose une conversation chiffrée avec TSStoat (client non officiel). » N'ajoute pas de lien.
3. Le TSStoat de Bob vérifie l'offre et montre un bouton « Accepter ».
4. Bob clique. Son client lance PQXDH et publie l'**acceptation** dans un `PreKeySignalMessage`. Le contenu chiffré porte son document d'identité.
5. Le client d'Alice vérifie l'acceptation, supprime les prekeys utilisées et passe la conversation en mode chiffré.

Règles :

- L'offre est liée à l'instance, au canal, au destinataire et à une date d'expiration (7 jours par défaut).
- Si deux offres se croisent, une règle déterministe choisit l'offre avec l'ID de message Stoat le plus petit.
- Tant que l'acceptation n'est pas arrivée, la conversation reste en clair et l'interface le dit.
- PQXDH et le ratchet post-quantique sont obligatoires. Refuse une session sans eux. Écris un test qui prouve qu'ils sont actifs.
- L'utilisateur peut annuler une offre ou refuser.

États : `Plain`, `OfferSent`, `OfferReceived`, `Encrypted`, `KeyChanged`, `NeedsRekey`. Écris la table complète des transitions. Teste chaque transition, permise ou interdite.

### 7.3 Messages privés

- Chaque message est chiffré pour chaque appareil actif du destinataire et pour les autres appareils de l'expéditeur.
- Le contenu chiffré porte : version, type, ID logique aléatoire, instance, canal, expéditeur, date, corps, réponse à, minuteur, pièces jointes, bourrage.
- Après déchiffrement, compare l'instance, le canal et l'expéditeur avec le contexte Stoat réel. Rejette toute différence. Cela bloque le transfert d'un message vers un autre canal.
- Bourre le contenu par paliers de taille. Documente les paliers.
- Types minimum : texte, édition, réaction, retrait de réaction, contrôle de groupe, changement de minuteur, fin du chiffrement.
- Les réponses, mentions et réactions d'une conversation chiffrée passent dans le contenu chiffré, pas dans les champs natifs de Stoat.
- Une édition remplace le message Stoat par un nouveau chiffré autonome. Accepte-la seulement si l'auteur est le même. N'autorise pas l'édition d'un message de contrôle.

### 7.4 Groupes privés

- Utilise les Sender Keys de libsignal. Distribue-les par les sessions deux à deux.
- L'activation demande un clic de chaque membre. Le bundle de groupe contient une prekey à usage unique et une prekey Kyber pour **chaque membre connu**. Il contient aussi une prekey Kyber de dernier recours pour un membre ajouté plus tard. Détecte et refuse la réutilisation d'une clé de base avec la clé de dernier recours.
- Mets les messages de distribution pour tous les membres dans une seule pièce jointe. Ne publie pas un message par membre.
- Un groupe devient chiffré quand tous ses membres ont activé TSStoat. Montre la liste des membres manquants. Avant cela, il reste en clair. Il n'y a pas de mode mixte dans un même groupe.
- La liste des membres vient du serveur, donc elle n'est pas fiable. À chaque nouveau membre ou appareil, bloque l'envoi jusqu'à la confirmation de l'utilisateur.
- Change la Sender Key après un départ, un changement d'appareil, 7 jours ou 500 messages. Fais la rotation au prochain envoi demandé par l'utilisateur.
- Documente que les Sender Keys offrent moins de récupération après compromission que les sessions à deux.

### 7.5 Transport sur Stoat

- Format court : `🔒 TSStoat · message chiffré` puis `TSS1:<base64url>`. Utilise-le si le message entier tient dans la limite de l'instance.
- Format long : la même phrase, avec une pièce jointe `message.tss`. L'offre, l'acceptation et la distribution de groupe utilisent en général ce format.
- L'enveloppe porte une version, un type et une liste de chiffrés par destinataire et appareil.
- Traite toute entrée comme hostile. Fixe des bornes strictes de taille, de nombre et de profondeur. Une version inconnue donne « Mets TSStoat à jour », sans plantage.

### 7.6 Fichiers avec age

1. Crée une identité age X25519 neuve pour chaque fichier.
2. Retire les métadonnées des images (EXIF, GPS) par défaut. Permets de les garder par un choix explicite. Si le format n'est pas géré, préviens avant l'envoi.
3. Bourre le contenu, puis chiffre-le en flux avec age.
4. Envoie le fichier sous un nom aléatoire et un type générique.
5. Mets dans le message Signal : l'identité age, le SHA-256 du chiffré, les tailles, le vrai nom et le vrai type.

Ne publie jamais le destinataire (clé publique) de cette identité, même dans un journal. Il fait partie du secret face à une attaque quantique future. Vérifie le SHA-256 avant le déchiffrement. Tiens compte du bourrage et de l'en-tête age dans la limite de 20 Mo. Montre une erreur claire si le fichier est trop gros.

### 7.7 Vérification et changement de clé

- Affiche le numéro de sécurité de libsignal (60 chiffres) et son QR code. Permets la comparaison par import d'une image de QR. La caméra est optionnelle.
- États d'un contact : `Non vérifié`, `Vérifié`, `Clé changée`.
- Un changement de clé retire l'état vérifié, bloque l'envoi et explique les causes possibles. Il ne propose pas « Continuer » comme choix par défaut.
- Un message en clair reçu dans une conversation chiffrée porte une alerte rouge.
- La fin du chiffrement se demande dans un message chiffré. Le serveur ne peut pas la provoquer. Chaque côté confirme.

### 7.8 Appareils, sauvegardes et pannes

- **Ajout d'un appareil** : le nouvel appareil affiche un destinataire age temporaire. L'ancien chiffre un paquet de liaison pour lui. L'utilisateur transporte ce paquet lui-même. Il ne passe pas par Stoat. Limite : 5 appareils.
- Un appareil volé connaît la clé d'identité. La révocation propose donc une nouvelle identité et prévient les contacts au prochain message.
- **Sauvegarde** : fichier age protégé par phrase secrète, avec une signature minisign. Il contient les identités, les contacts vérifiés, les réglages et l'historique. **Il ne contient ni sessions, ni prekeys, ni Sender Keys**, car leur restauration réutiliserait des clés. Après restauration, l'installation prend un nouvel ID d'appareil et refait ses échanges.
- La signature d'une sauvegarde est contrôlée après son déchiffrement, avec la clé publique du compte si elle est connue. Dis clairement quand cette clé n'est pas encore connue.
- **Message illisible** : montre un état clair et un bouton « Renouveler la session ». N'envoie rien automatiquement.

## 8. Stockage local

- `vault.age` : fichier age avec phrase secrète. Il contient une clé maître aléatoire de 256 bits. Règle le facteur scrypt pour viser environ une seconde, avec un minimum documenté.
- Dérive des sous-clés distinctes par usage avec HKDF.
- Chiffre chaque enregistrement SQLite avec XChaCha20-Poly1305 et un nonce aléatoire. Lie la table, la clé primaire et la version comme données associées. Une copie d'un enregistrement vers une autre ligne doit échouer.
- Remplace les identifiants indexés sensibles par un HMAC.
- Écris dans **une seule transaction** le nouvel état du ratchet et le message déchiffré. Une panne entre les deux ferait perdre le message.
- Conserve le texte des messages envoyés. Leur auteur ne peut pas les déchiffrer depuis Stoat.
- Fais la recherche avec un index en mémoire, construit après le déverrouillage.
- Phrase secrète : 12 caractères minimum, estimation de robustesse, et générateur de phrase. Aucun moyen de récupération caché. Avertis l'utilisateur.
- Verrouillage manuel, et automatique après 15 minutes d'inactivité par défaut. Efface alors les clés de la mémoire, coupe le WebSocket et vide l'interface.
- Droits : `0700` pour les dossiers et `0600` pour les fichiers sous Unix. ACL limitée à l'utilisateur sous Windows. Écriture atomique. Une seule instance par profil.
- Utilise `zeroize` et `secrecy`. Désactive les core dumps si une API sûre existe. Documente la limite du swap et de l'hibernation.
- Prévois des migrations de schéma, avec un test depuis chaque ancienne version.

## 9. Interface web locale

### Accès

- Écoute seulement sur `127.0.0.1`, port aléatoire par défaut. N'offre aucune option pour écouter sur une autre adresse.
- Au lancement, crée un jeton d'amorçage de 256 bits, à usage unique, valable 60 secondes. **Ne le passe pas dans les arguments du navigateur**, car les autres utilisateurs peuvent voir la liste des processus. Écris un fichier de redirection local en `0600`, ouvre-le, puis supprime-le. Le jeton est dans le fragment de l'URL. Efface le fragment après lecture.
- L'interface échange ce jeton contre un jeton de session. Envoie-le dans l'en-tête `Authorization`, et dans la première trame du WebSocket local. **N'utilise pas de cookie** : les cookies ne sont pas isolés par port sur localhost. Garde le jeton dans `sessionStorage`.
- Demande ensuite la phrase secrète. Le jeton seul ne donne accès à aucune donnée. Limite les essais avec un délai croissant.

### Protection

- Vérifie `Host` exactement, contre le DNS rebinding. Vérifie `Origin` sur le WebSocket et sur chaque écriture. N'active pas CORS.
- CSP : `default-src 'none'`, puis le strict nécessaire en `'self'`. WebAssembly demande `'wasm-unsafe-eval'`. N'utilise ni `'unsafe-inline'`, ni `'unsafe-eval'`. Attention au script en ligne que Trunk peut générer : place-le dans un fichier ou utilise son hash.
- Ajoute Trusted Types si compatible, `frame-ancestors 'none'`, `nosniff`, `Referrer-Policy: no-referrer`, COOP, CORP, `Cache-Control: no-store` et une `Permissions-Policy` minimale.
- Aucune ressource externe. Le binaire relaie avatars, emojis et images de l'instance. Le relais accepte seulement les hôtes annoncés par l'instance. Bloque les adresses privées, les redirections vers un autre hôte et les réponses trop grosses.
- Dans une conversation chiffrée, ne génère aucun aperçu de lien.
- Analyse le Markdown en nœuds typés. N'injecte jamais de HTML (`inner_html` interdit). Autorise seulement les liens `http`, `https` et `mailto`. Montre l'adresse réelle avant d'ouvrir un lien externe.
- Affiche en ligne seulement les images matricielles, l'audio et la vidéo d'une liste permise. SVG, HTML et PDF sont des téléchargements.
- Signale les caractères bidirectionnels et invisibles trompeurs dans les noms.
- Les notifications du système masquent le contenu par défaut.

### Ergonomie

- Disposition familière : serveurs, salons, messages, membres. Crée une identité visuelle propre. Ne copie pas le logo Stoat.
- Un badge permanent montre « Chiffré et vérifié », « Chiffré, non vérifié » ou « En clair ». Utilise une icône et un texte, pas seulement une couleur.
- Français et anglais, thèmes clair et sombre, navigation au clavier, WCAG 2.2 AA, adaptation aux petits écrans.
- Traite les états vide, chargement, hors ligne, erreur et limite de débit.
- L'assistant de premier lancement crée le coffre, explique les limites, puis connecte le compte.

## 10. Fonctions du client Stoat

Le client doit couvrir :

- connexion par e-mail et mot de passe, MFA (TOTP et code de récupération), import d'un jeton, déconnexion, liste et révocation des sessions ;
- instance officielle ou auto-hébergée, en HTTPS. HTTP n'est permis que pour un hôte de boucle locale, en build de test ;
- plusieurs comptes, avec un profil et un coffre isolés pour chacun ;
- amis : demandes, acceptation, retrait, blocage ;
- messages privés, groupes, serveurs, catégories, salons, rôles et permissions ;
- envoi, édition, suppression, réponse, mention, réaction, épinglage, recherche, Markdown et emojis ;
- pièces jointes multiples, avec progression et annulation ;
- non-lus, accusé de lecture Stoat, indicateur de saisie, statut et présence ;
- profils, avatars, invitations ;
- gestion des serveurs et modération, selon les permissions réelles ;
- signalement d'un contenu avec l'API Stoat. Avant le signalement d'un message chiffré, dis exactement ce qui sera révélé ;
- messages éphémères, avec effacement local. Dis que ce minuteur n'efface pas la copie chiffrée du serveur ;
- reconnexion avec attente croissante et aléatoire, rattrapage de l'historique et suppression des doublons.

L'indicateur de saisie est désactivé par défaut dans les conversations chiffrées.

Établis en phase 0 une matrice « point d'API → fonction → test » dans `docs/API_COVERAGE.md`. Marque chaque point : fait, hors périmètre avec raison, ou bloqué.

**Hors périmètre de la v1 :**

- appels audio et vidéo : ils demandent LiveKit et une étude E2EE séparée. Affiche un message qui renvoie vers le client officiel ;
- E2EE dans les salons de serveur : l'appartenance change trop vite et dépend du serveur. Ils restent en clair, avec le badge ;
- création de compte et CAPTCHA : renvoie vers le client officiel. Ne contourne rien ;
- applications mobiles.

## 11. Ligne de commande et distribution

Commandes : `tsstoat` (lance tout), `--no-open`, `--profile`, `backup export`, `backup import`, `verify-release <fichier>`, `update check`, `doctor`, `version`. Aucun secret en argument : lis-les au terminal sans écho, ou sur l'entrée standard.

- Cibles : Linux x86_64 et aarch64, macOS aarch64 et x86_64, Windows x86_64. Construis nativement en CI, car BoringSSL complique la compilation croisée.
- Écris les workflows GitHub Actions. Fige chaque action par SHA. Donne des permissions minimales.
- Une release contient : binaires, `SHA256SUMS`, `SHA256SUMS.minisig2`, SBOM et attestation de provenance.
- **Clé publique de release** (ma clé personnelle, SLH-DSA-SHA2-128s, ID `CEFAA62E8FF79B21`) :

  ```text
  untrusted comment: minisign2 public key CEFAA62E8FF79B21
  U0whm/ePLqb6zlMbLD0ESf47S/jiF0Nmhibo5KZqtIl0c1m95kQc3GUX
  ```

  Mets-la dans `keys/release.minisign2.pub` et embarque-la dans le binaire. Source : `https://canevet.eu/assets/clefs/Raphael_CANEVET.minisign2.pub`. En phase 0, compare la clé ci-dessus avec cette source. En cas de différence, n'en choisis pas une : note un blocage.
- Le binaire ne télécharge jamais cette clé. Il utilise seulement la copie embarquée.
- **La clé secrète reste chez moi, hors ligne.** Ne la demande pas, ne la cherche pas sur la machine et ne la mets pas dans les secrets de la CI. La CI construit une release en brouillon. Je télécharge `SHA256SUMS`, je le contrôle, je le signe en local, puis j'ajoute la signature et je publie. Écris cette procédure exacte dans `docs/RELEASING.md`.
- Cette clé signe aussi mes autres logiciels. Une signature valide ne suffit donc pas. Le commentaire de confiance doit contenir `product=TSStoat version=<x.y.z>`. Le vérificateur exige ce produit et cette version, puis contrôle le SHA-256 de chaque fichier.
- Pour les tests, crée une paire de clés jetable. Un build de production ne doit jamais accepter la clé de test.
- Écris la procédure de remplacement de la clé de release, en cas de perte ou de vol.
- `update check` est manuel. Il vérifie la signature, le nom du produit, la plateforme et la version. Il refuse un retour en arrière. Il ne remplace jamais le binaire sans confirmation.
- Vise des builds reproductibles. Documente les écarts restants.

## 12. Tests et contrôles

`cargo xtask verify` est la porte unique. Il renvoie 0 seulement si tout passe. Il finit par `TSSTOAT VERIFY: PASS`. Il lance :

1. `cargo fmt --check` et `clippy` sur tout le workspace, avec `-D warnings` ;
2. les tests unitaires, d'intégration et de propriété ;
3. `cargo deny` (licences, avis, sources git permises) et `cargo audit` ;
4. la compilation de l'interface et du binaire de release ;
5. les tests de bout en bout ;
6. la recherche de secrets et de marqueurs interdits dans le code livré.

Tests exigés :

- **Serveur simulé** : REST, WebSocket, fichiers, MFA, limites de débit, coupures. Donne-lui un mode hostile : rejeu, réordonnancement, suppression, faux auteur, membre fantôme, réponse géante. Base ses réponses sur la spec figée et le code serveur, pas sur ce que le client attend.
- **Bout en bout** : deux ou trois vrais binaires TSStoat et un client « normal » en clair, sur le serveur simulé. Pilote l'interface avec un vrai navigateur. Playwright est permis pour les tests, jamais dans le produit.
- **Preuve d'E2EE** : place des marqueurs uniques dans les messages, noms et fichiers. Cherche-les dans tout ce que le serveur a reçu, dans le dossier de données et dans les journaux. Le résultat doit être vide.
- **Propriétés** (`proptest`) : ordre aléatoire, pertes, doublons et pannes entre chaque étape d'écriture.
- **Fuzzing** (`cargo-fuzz`) : enveloppe, document d'identité, événements Stoat, Markdown et import de sauvegarde. Lance au moins 10 minutes par cible en phase 11.
- **Interopérabilité** : l'outil `age` ouvre nos sauvegardes. L'outil `minisign` 2.0 ou plus récent vérifie nos signatures `.minisig2`.
- **Interface locale** : mauvais `Host`, mauvais `Origin`, jeton absent ou réutilisé, iframe, HTML et SVG malveillants.
- **Vecteurs figés** pour chaque format du protocole, afin de garantir la compatibilité.
- Couverture de lignes : 90 % minimum pour `tss-crypto`, `tss-wire` et `tss-store`, 75 % pour l'ensemble hors interface. N'écris pas de tests vides pour atteindre ce chiffre.

Si Docker est disponible, ajoute un test facultatif contre une instance Stoat auto-hébergée.

## 13. Licence, nom et documentation

- Licence : **AGPL-3.0-only**, imposée par l'usage de libsignal. Ajoute les notices des dépendances. L'interface donne un accès au code source.
- Affiche partout où c'est utile : « Client non officiel, sans lien avec Stoat ni avec Signal ». La documentation de Stoat demande qu'un client personnalisé avertisse des risques : fais-le au premier lancement.
- Nom complet : « Truly Safe Stoat ». Centralise le nom dans une seule constante.
- Documents à fournir : `README.md` (français et anglais), `SECURITY.md`, `docs/THREAT_MODEL.md`, `docs/PROTOCOL.md`, `docs/ARCHITECTURE.md`, `docs/USER_GUIDE.md`, `docs/BUILDING.md`, `docs/RELEASING.md`, `docs/API_COVERAGE.md`, `CHANGELOG.md`.
- Code, commentaires et commits en anglais. Guide utilisateur et interface en français et en anglais.

## 14. Phases

| Phase | Contenu | Critère de sortie |
|---|---|---|
| 0 | Recherche. Prototype libsignal : PQXDH, ratchet post-quantique et Sender Keys dans un petit binaire | `docs/research.md` et `docs/API_COVERAGE.md` complets. Le prototype compile et passe |
| 1 | Workspace, `xtask`, CI, modèle de menace, protocole écrit | `cargo xtask verify` passe |
| 2 | Coffre et base chiffrée | Tests I7, I8, permutation d'enregistrements et panne passent |
| 3 | `tss-wire` et `tss-crypto` complets | Tests de session, groupe, fichier et signature passent. Relecture faite |
| 4 | Client Stoat et serveur simulé | Connexion MFA, synchronisation et envoi en clair passent |
| 5 | Serveur web local et protections | Tests d'attaque de l'interface locale passent. Relecture faite |
| 6 | Interface complète en clair | Un parcours quotidien complet passe dans le navigateur |
| 7 | E2EE en message privé, fichiers, vérification | Preuve d'E2EE et tests du serveur hostile passent. Relecture faite |
| 8 | E2EE en groupe | Ajout, départ, membre fantôme et rotation passent avec 3 clients |
| 9 | Appareils et sauvegardes | Liaison, révocation et restauration passent sans réutilisation de clé |
| 10 | Reste de l'API, traductions, accessibilité, notifications | La matrice n'a plus de point sans statut |
| 11 | Durcissement, fuzzing, performance, documentation, release | Tous les critères de la section 15 passent. Relecture faite |

Objectifs de performance : interface prête en moins de 2 s après le déverrouillage avec 50 000 messages locaux, et moins de 300 Mo de mémoire au repos. Mesure ces valeurs. Note les écarts sans les cacher.

## 15. Définition de « terminé »

- [ ] `cargo xtask verify` passe depuis un clone propre.
- [ ] Chaque invariant I1 à I12 a une preuve listée dans `docs/INVARIANTS.md` : test, règle d'outil ou revue.
- [ ] Deux clients TSStoat échangent des messages et des fichiers chiffrés. Le serveur ne voit aucun marqueur clair.
- [ ] Trois clients TSStoat utilisent un groupe chiffré, avec un ajout et un départ.
- [ ] Un client TSStoat et un client normal parlent en clair, sans gêne et avec le bon badge.
- [ ] Une fermeture brutale pendant l'envoi ou la réception ne perd pas de message et ne réutilise pas de clé.
- [ ] Toutes les phases sont cochées dans `PROGRESS.md`, avec leur preuve.
- [ ] Il ne reste aucun écart critique ou élevé issu des relectures.
- [ ] Les limites et les blocages sont écrits, sans euphémisme.

Quand tout est fait, donne-moi un rapport court : ce qui marche, ce qui ne marche pas, les écarts avec cette spec, les risques restants, la sortie finale de `cargo xtask verify`, et les étapes que je dois faire moi-même. Recommande un audit externe avant tout usage à risque.

Commence par la phase 0.
