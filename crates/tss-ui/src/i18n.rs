//! Texts in French and English. A missing translation does not compile.
use tss_ipc::{ErrorCode, Locale};

macro_rules! texts {
    ($($key:ident: $fr:literal, $en:literal;)*) => {
        pub struct Texts { $(pub $key: &'static str,)* }
        static FR: Texts = Texts { $($key: $fr,)* };
        static EN: Texts = Texts { $($key: $en,)* };
        #[cfg(test)]
        const ALL: &[(&str, &str, &str)] = &[$((stringify!($key), $fr, $en),)*];
    };
}

pub fn texts(locale: Locale) -> &'static Texts {
    match locale {
        Locale::Fr => &FR,
        Locale::En => &EN,
    }
}

/// Replaces `{}` in a translated text.
pub fn fill(template: &str, value: impl std::fmt::Display) -> String {
    template.replacen("{}", &value.to_string(), 1)
}

pub fn error_text(t: &'static Texts, code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::Unauthorized => t.err_unauthorized,
        ErrorCode::BadRequest => t.err_bad_request,
        ErrorCode::Locked => t.err_locked,
        ErrorCode::WrongPassphrase => t.err_wrong_passphrase,
        ErrorCode::WeakPassphrase => t.err_weak_passphrase,
        ErrorCode::VaultExists => t.err_vault_exists,
        ErrorCode::NotLoggedIn => t.err_not_logged_in,
        ErrorCode::InvalidCredentials => t.err_invalid_credentials,
        ErrorCode::MfaRequired => t.err_mfa_required,
        ErrorCode::AccountUnfinished => t.err_account_unfinished,
        ErrorCode::InvalidMfaCode => t.err_invalid_mfa,
        ErrorCode::WeakPassword => t.err_weak_password,
        ErrorCode::UsernameTaken => t.err_username_taken,
        ErrorCode::InvalidUsername => t.err_invalid_username,
        ErrorCode::EmailRefused => t.err_email_refused,
        ErrorCode::AnswerLost => t.err_answer_lost,
        ErrorCode::InvalidInstance => t.err_invalid_instance,
        ErrorCode::PermissionDenied => t.err_permission,
        ErrorCode::NotFound => t.err_not_found,
        ErrorCode::Conflict => t.err_conflict,
        ErrorCode::PrivacyMismatch => t.err_privacy_mismatch,
        ErrorCode::SendBlocked => t.err_send_blocked,
        ErrorCode::EncryptionFailed => t.err_encryption,
        ErrorCode::TooLarge => t.err_too_large,
        ErrorCode::UnsupportedFile => t.err_unsupported_file,
        ErrorCode::RateLimited => t.err_rate_limited,
        ErrorCode::Offline => t.err_offline,
        ErrorCode::ProxyFailed => t.err_proxy,
        ErrorCode::InstanceRejected => t.err_instance,
        ErrorCode::Unsupported => t.err_unsupported,
        ErrorCode::Internal => t.err_internal,
    }
}

texts! {
    // General.
    unofficial: "Client non officiel, sans lien avec Stoat ni avec Signal", "Unofficial client, not affiliated with Stoat or Signal";
    source_code: "Code source (AGPL-3.0)", "Source code (AGPL-3.0)";
    close: "Fermer", "Close";
    cancel: "Annuler", "Cancel";
    confirm: "Confirmer", "Confirm";
    save: "Enregistrer", "Save";
    create: "Créer", "Create";
    delete: "Supprimer", "Delete";
    edit: "Modifier", "Edit";
    copy: "Copier", "Copy";
    copied: "Copié", "Copied";
    remove: "Retirer", "Remove";
    add: "Ajouter", "Add";
    back: "Retour", "Back";
    retry: "Réessayer", "Try again";
    loading: "Chargement…", "Loading…";
    name: "Nom", "Name";
    description: "Description", "Description";
    search: "Rechercher", "Search";
    skip_to_messages: "Aller aux messages", "Skip to messages";
    menu: "Menu", "Menu";
    none: "Aucun", "None";
    suspicious_text: "Ce texte contient des caractères invisibles ou trompeurs", "This text contains invisible or deceptive characters";
    // Link with the program.
    no_session_title: "Ouvre TSStoat depuis le programme", "Open TSStoat from the program";
    no_session_body: "Cette page n'a pas d'accès valide. Relance TSStoat, ou utilise l'adresse qu'il affiche.", "This page has no valid access. Start TSStoat again, or use the address that it shows.";
    link_lost: "Le programme TSStoat ne répond plus. Nouvelle tentative…", "The TSStoat program does not answer. Trying again…";
    offline: "Hors ligne. Nouvelle tentative dans {} s.", "Offline. New try in {} s.";
    connecting: "Connexion à l'instance…", "Connecting to the instance…";
    rate_limited: "Limite de débit atteinte. Attente : {} s.", "Rate limit reached. Wait: {} s.";
    // First launch.
    welcome: "Bienvenue dans TSStoat", "Welcome to TSStoat";
    welcome_intro: "TSStoat est un client pour Stoat qui ajoute le chiffrement de bout en bout. Lis d'abord ses limites.", "TSStoat is a client for Stoat that adds end-to-end encryption. Read its limits first.";
    limit_custom_client: "C'est un client personnalisé. Stoat ne le contrôle pas et ne l'assiste pas. Un client personnalisé peut mettre ton compte en danger : utilise seulement un programme de confiance.", "This is a custom client. Stoat does not control or support it. A custom client can put your account at risk: only use a program that you trust.";
    limit_metadata: "Stoat voit toujours qui parle à qui, quand, la taille approchée et les membres des groupes.", "Stoat always sees who speaks to whom, when, the approximate size and the members of groups.";
    limit_tofu: "Au premier contact, une instance malveillante peut se placer entre vous. Comparez votre numéro de sécurité par un autre moyen.", "At first contact, a malicious instance can sit between you. Compare your safety number by another channel.";
    limit_machine: "Un ordinateur compromis, une extension de navigateur malveillante ou un correspondant qui copie tes messages ne sont pas couverts.", "A compromised computer, a malicious browser extension or a contact who copies your messages are not covered.";
    limit_clear: "Les salons de serveur et les conversations en clair ne sont pas protégés.", "Server channels and clear conversations are not protected.";
    limit_audit: "Ce logiciel n'a pas eu d'audit externe.", "This software has had no external audit.";
    understood: "J'ai lu ces limites", "I have read these limits";
    vault_title: "Crée ta phrase secrète", "Create your passphrase";
    vault_intro: "Elle protège tes clés et tes messages sur cet ordinateur. Personne ne peut la retrouver : si tu la perds, tes données locales sont perdues.", "It protects your keys and your messages on this computer. Nobody can recover it: if you lose it, your local data is lost.";
    passphrase: "Phrase secrète", "Passphrase";
    passphrase_again: "Répète la phrase secrète", "Repeat the passphrase";
    passphrase_mismatch: "Les deux phrases sont différentes", "The two passphrases are different";
    passphrase_minimum: "12 caractères minimum", "12 characters minimum";
    passphrase_generate: "Proposer une phrase", "Suggest a passphrase";
    passphrase_generated: "Écris cette phrase dans un endroit sûr :", "Write this passphrase in a safe place:";
    strength_weak: "Trop faible (environ {} bits)", "Too weak (about {} bits)";
    strength_ok: "Acceptable (environ {} bits)", "Acceptable (about {} bits)";
    create_vault: "Créer le coffre", "Create the vault";
    unlock_title: "Coffre verrouillé", "Vault locked";
    unlock: "Déverrouiller", "Unlock";
    unlocking: "Déverrouillage…", "Unlocking…";
    lock: "Verrouiller", "Lock";
    // Account.
    login_title: "Connecte ton compte Stoat", "Connect your Stoat account";
    login_no_signup: "Pour créer un compte, utilise le client officiel.", "To create an account, use the official client.";
    instance: "Adresse de l'API de l'instance", "Address of the instance API";
    email: "E-mail", "E-mail";
    password: "Mot de passe", "Password";
    login: "Se connecter", "Log in";
    logout: "Se déconnecter", "Log out";
    login_with_token: "Utiliser un jeton de session", "Use a session token";
    login_with_password: "Utiliser un mot de passe", "Use a password";
    token: "Jeton de session", "Session token";
    mfa_title: "Vérification en deux étapes", "Two-step verification";
    mfa_method: "Méthode", "Method";
    mfa_totp: "Code de l'application", "Code of the application";
    mfa_recovery: "Code de récupération", "Recovery code";
    // Navigation.
    home: "Accueil", "Home";
    servers: "Serveurs", "Servers";
    channels: "Salons", "Channels";
    conversations: "Conversations", "Conversations";
    saved_notes: "Notes personnelles", "Saved notes";
    friends: "Amis", "Friends";
    members: "Membres", "Members";
    settings: "Réglages", "Settings";
    unread: "non lu", "unread";
    mentions_count: "{} mentions", "{} mentions";
    no_conversation: "Aucune conversation. Ajoute un ami pour commencer.", "No conversation. Add a friend to start.";
    empty_channel: "Aucun message ici.", "No message here.";
    voice_out_of_scope: "TSStoat ne gère pas les appels. Utilise le client officiel pour ce salon.", "TSStoat does not support calls. Use the official client for this channel.";
    new_group: "Nouveau groupe", "New group";
    group_name: "Nom du groupe", "Group name";
    add_server: "Ajouter un serveur", "Add a server";
    create_server: "Créer un serveur", "Create a server";
    join_server: "Rejoindre avec une invitation", "Join with an invite";
    invite_code: "Code ou lien d'invitation", "Invite code or link";
    preview: "Voir", "Preview";
    join: "Rejoindre", "Join";
    invite_summary: "Invitation vers :", "Invite to:";
    members_number: "{} membres", "{} members";
    // Privacy.
    badge_verified: "Chiffré et vérifié", "Encrypted and verified";
    badge_unverified: "Chiffré, non vérifié", "Encrypted, not verified";
    badge_clear: "En clair", "Not encrypted";
    next_clear: "Le prochain message part en clair. L'instance peut le lire.", "The next message is not encrypted. The instance can read it.";
    next_encrypted: "Le prochain message part chiffré.", "The next message is encrypted.";
    next_blocked: "Envoi bloqué.", "Sending is blocked.";
    who_reads: "Qui peut lire ?", "Who can read?";
    reads_nobody: "Personne : aucun message ne part.", "Nobody: no message is sent.";
    reads_clear_direct: "Toi, {} et l'instance", "You, {} and the instance";
    reads_clear_group: "Les membres du groupe et l'instance", "The members of the group and the instance";
    reads_clear_notes: "Toi et l'instance", "You and the instance";
    reads_clear_server: "Les personnes qui ont accès à ce salon, et l'instance", "The people who have access to this channel, and the instance";
    reads_verified_direct: "Seulement toi et {}", "Only you and {}";
    reads_verified_group: "Seulement les membres du groupe, tous vérifiés", "Only the members of the group, all verified";
    reads_unverified_direct: "Toi et {}, si sa clé est la bonne. Compare le numéro de sécurité.", "You and {}, if their key is the right one. Compare the safety number.";
    reads_unverified_group: "Les membres du groupe, si leurs clés sont les bonnes. Compare leurs numéros de sécurité.", "The members of the group, if their keys are the right ones. Compare their safety numbers.";
    reads_next: "Cela concerne le prochain message.", "This is about the next message.";
    reads_metadata: "L'instance voit toujours avec qui tu parles, et quand.", "The instance always sees who you talk to, and when.";
    encrypt_enable: "Activer le chiffrement", "Enable encryption";
    encrypt_offer_sent: "Offre de chiffrement envoyée. La conversation reste en clair jusqu'à l'acceptation.", "Encryption offer sent. The conversation stays in clear until it is accepted.";
    encrypt_offer_received: "{} propose de chiffrer cette conversation. Elle reste en clair jusqu'à ton accord.", "{} offers to encrypt this conversation. It stays in clear until you accept.";
    encrypt_missing: "Le groupe reste en clair. Ces membres n'ont pas encore activé le chiffrement :", "The group stays in clear. These members have not enabled encryption yet:";
    offer_expires: "L'offre expire le {}.", "The offer expires on {}.";
    accept: "Accepter", "Accept";
    refuse: "Refuser", "Refuse";
    offer_cancel: "Annuler l'offre", "Cancel the offer";
    key_changed_title: "La clé de sécurité de {} a changé. L'envoi est bloqué.", "The security key of {} has changed. Sending is blocked.";
    key_changed_causes: "Causes possibles : une nouvelle installation, une révocation d'appareil, ou quelqu'un qui intercepte la conversation. Compare le numéro de sécurité par un autre moyen avant de continuer.", "Possible causes: a new installation, a revoked device, or someone who intercepts the conversation. Compare the safety number by another channel before you continue.";
    key_changed_refuse: "Garder l'ancienne clé", "Keep the old key";
    key_changed_refuse_confirm: "TSStoat continue avec l'ancienne clé. Si cette personne a vraiment changé de clé, elle ne peut pas lire tes messages. Continuer ?", "TSStoat continues with the old key. If this person really changed their key, they cannot read your messages. Continue?";
    renewal_offered: "{} demande de renouveler la session, par exemple après l'ajout d'un appareil. La conversation reste chiffrée.", "{} asks to renew the session, for example after they added a device. The conversation stays encrypted.";
    renewal_sent: "Renouvellement demandé. Il commence avec l'accord de l'autre personne.", "Renewal requested. It starts when the other person agrees.";
    members_differ: "Un membre du groupe ne voit pas la même liste de membres que toi. L'instance ment peut-être à l'un de vous. Comparez vos listes par un autre moyen que Stoat.", "A member of the group does not see the same list of members as you. The instance may lie to one of you. Compare your lists by another channel than Stoat.";
    key_changed_accept: "Accepter la nouvelle clé sans la vérifier", "Accept the new key without verification";
    new_members_title: "Nouveaux membres ou appareils non confirmés. L'envoi est bloqué.", "New members or devices are not confirmed. Sending is blocked.";
    new_members_body: "La liste vient du serveur. Confirme seulement si tu attendais ces personnes :", "The list comes from the server. Confirm only if you expected these people:";
    new_members_accept: "Confirmer ces membres", "Confirm these members";
    needs_rekey: "La session ne marche plus. Aucun message ne part avant son renouvellement.", "The session no longer works. No message is sent until it is renewed.";
    encrypted_elsewhere: "Tu utilises déjà le chiffrement avec ces personnes, sur un autre appareil ou dans une autre conversation. Rien ne part en clair sans ton accord. Active le chiffrement, ou choisis le clair.", "You already use encryption with these people, on another device or in another conversation. Nothing leaves in clear text without your consent. Enable encryption, or choose clear text.";
    person_changed: "Le serveur montre maintenant une autre personne dans cette conversation chiffrée. L'envoi est bloqué. Cela peut être une attaque : préviens ton contact par un autre moyen.", "The server now shows another person in this encrypted conversation. Sending is blocked. This can be an attack: tell your contact by another channel.";
    state_unavailable: "L'état du chiffrement n'est pas lisible pour le moment. Aucun message ne part. Si cela dure, redémarre TSStoat.", "The state of the encryption cannot be read now. No message is sent. If this lasts, restart TSStoat.";
    allow_clear: "Écrire en clair ici", "Write in clear text here";
    renew_session: "Renouveler la session", "Renew the session";
    safety_number: "Numéro de sécurité", "Safety number";
    safety_intro: "Compare ces 60 chiffres avec {}, de vive voix ou par un autre moyen que Stoat. S'ils sont identiques, personne ne s'interpose.", "Compare these 60 digits with {}, in person or by another channel than Stoat. If they are the same, nobody is in between.";
    safety_qr: "QR code du numéro de sécurité", "QR code of the safety number";
    safety_import: "Comparer avec une image de QR code", "Compare with an image of a QR code";
    safety_match: "Les numéros sont identiques.", "The numbers are the same.";
    safety_mismatch: "Les numéros sont différents. Ne marque pas ce contact comme vérifié.", "The numbers are different. Do not mark this contact as verified.";
    safety_unreadable: "Aucun QR code lisible dans cette image.", "No readable QR code in this image.";
    mark_verified: "Marquer comme vérifié", "Mark as verified";
    unmark_verified: "Retirer la vérification", "Remove the verification";
    trust_verified: "Vérifié", "Verified";
    trust_unverified: "Non vérifié", "Not verified";
    trust_changed: "Clé changée", "Key changed";
    end_encryption: "Arrêter le chiffrement", "End encryption";
    end_encryption_confirm: "Les prochains messages seront lisibles par l'instance. Chaque côté doit confirmer. Continuer ?", "The instance will be able to read the next messages. Each side must confirm. Continue?";
    end_requested_by_me: "Tu as demandé d'arrêter le chiffrement. La conversation reste chiffrée jusqu'à l'accord de l'autre personne. Elle peut donc devenir claire à tout moment.", "You asked to end encryption. The conversation stays encrypted until the other person agrees. It can then become clear at any time.";
    consent_clear: "Tu as écrit ce texte pour une conversation chiffrée. Elle est maintenant en clair : l'instance pourra le lire.", "You wrote this text for an encrypted conversation. It is now in clear: the instance will be able to read it.";
    consent_clear_accept: "Autoriser l'envoi en clair", "Allow sending in clear";
    end_requested: "{} demande d'arrêter le chiffrement. La conversation reste chiffrée jusqu'à ton accord.", "{} asks to end encryption. The conversation stays encrypted until you agree.";
    timer: "Messages éphémères", "Disappearing messages";
    timer_now: "Effacement local : {}", "Local deletion: {}";
    timer_limit: "Le minuteur efface les copies locales. Il n'efface pas la copie chiffrée sur le serveur.", "The timer erases local copies. It does not erase the encrypted copy on the server.";
    timer_off: "Désactivé", "Off";
    hour: "1 heure", "1 hour";
    day: "1 jour", "1 day";
    week: "1 semaine", "1 week";
    // Messages.
    messages: "Messages", "Messages";
    message_to: "Message pour {}", "Message to {}";
    cannot_send: "Tu n'as pas la permission d'écrire ici.", "You are not allowed to write here.";
    send: "Envoyer", "Send";
    attach: "Joindre un fichier", "Attach a file";
    keep_metadata: "Garder les métadonnées des images (lieu, appareil)", "Keep image metadata (place, device)";
    metadata_not_removed: "Métadonnées non retirées : ce format n'est pas géré. Le fichier peut contenir un lieu.", "Metadata not removed: this format is not supported. The file can contain a place.";
    emoji: "Emoji", "Emoji";
    reply: "Répondre", "Reply";
    replying_to: "Réponse à {}", "Replying to {}";
    mention_author: "Mentionner l'auteur", "Mention the author";
    editing: "Modification du message", "Editing the message";
    edited: "modifié", "edited";
    react: "Réagir", "React";
    pin: "Épingler", "Pin";
    unpin: "Désépingler", "Unpin";
    pinned: "Messages épinglés", "Pinned messages";
    copy_text: "Copier le texte", "Copy the text";
    report: "Signaler", "Report";
    more: "Plus d'actions", "More actions";
    delete_message_confirm: "Supprimer ce message pour tout le monde ?", "Delete this message for everyone?";
    older: "Messages plus anciens", "Older messages";
    newer: "Revenir aux messages récents", "Back to recent messages";
    typing_one: "{} écrit…", "{} is typing…";
    typing_many: "Plusieurs personnes écrivent…", "Several people are typing…";
    state_queued: "En attente", "Waiting";
    state_sending: "Envoi {} %", "Sending {} %";
    not_send: "Ne pas envoyer", "Do not send";
    state_failed: "Non envoyé : {}", "Not sent: {}";
    failed_elsewhere: "Un message n'est pas parti dans : {}", "A message was not sent in: {}";
    quoted_missing: "Message d'origine non disponible", "Original message not available";
    alert_clear: "Attention : ce message est arrivé EN CLAIR dans une conversation chiffrée. L'instance peut l'avoir lu ou écrit.", "Warning: this message arrived IN CLEAR in an encrypted conversation. The instance may have read or written it.";
    unreadable_no_session: "Message illisible : session inconnue.", "Unreadable message: unknown session.";
    unreadable_damaged: "Message illisible : contenu endommagé.", "Unreadable message: damaged content.";
    unreadable_context: "Message rejeté : il ne vient pas de cette conversation ou de cet auteur.", "Message rejected: it does not come from this conversation or author.";
    unreadable_device: "Message illisible : il n'est pas destiné à cet appareil.", "Unreadable message: it is not for this device.";
    unreadable_version: "Message illisible : mets TSStoat à jour.", "Unreadable message: update TSStoat.";
    download: "Télécharger", "Download";
    show_media: "Afficher", "Show";
    file_encrypted: "chiffré", "encrypted";
    text_too_long: "Message trop long, de {} octets. Un accent ou un emoji compte pour plusieurs octets.", "Message too long, by {} bytes. An accent or an emoji counts for several bytes.";
    too_many_files: "Trop de fichiers. Maximum : {}", "Too many files. Maximum: {}";
    file_too_big: "Fichier trop gros : {}", "File too big: {}";
    link_title: "Ouvrir ce lien externe ?", "Open this external link?";
    link_body: "Adresse réelle :", "Real address:";
    link_open: "Ouvrir dans un nouvel onglet", "Open in a new tab";
    link_outside_proxy: "Ton navigateur ouvre ce lien, pas TSStoat. Il n'utilise pas le proxy de TSStoat : le site peut voir ton adresse IP. Pour rester caché, copie l'adresse dans Tor Browser.", "Your browser opens this link, not TSStoat. It does not use the proxy of TSStoat: the site can see your IP address. To stay hidden, copy the address into Tor Browser.";
    webhook: "nom choisi par un robot", "name chosen by a bot";
    bot: "robot", "bot";
    // Search.
    search_local: "Recherche dans ton historique chiffré et dans les messages en clair déjà chargés", "Search your encrypted history and the clear messages that are already loaded";
    search_instance: "Chercher aussi sur l'instance (elle voit ta recherche)", "Also search on the instance (it sees your search)";
    search_empty: "Aucun résultat.", "No result.";
    // System notices.
    sys_added: "{} a rejoint le groupe", "{} joined the group";
    sys_removed: "{} a été retiré du groupe", "{} was removed from the group";
    sys_joined: "{} a rejoint le serveur", "{} joined the server";
    sys_left: "{} est parti", "{} left";
    sys_kicked: "{} a été expulsé", "{} was kicked";
    sys_banned: "{} a été banni", "{} was banned";
    sys_renamed: "Nouveau nom : {}", "New name: {}";
    sys_description: "{} a changé la description", "{} changed the description";
    sys_icon: "{} a changé l'icône", "{} changed the icon";
    sys_owner: "{} est le nouveau propriétaire", "{} is the new owner";
    sys_pinned: "{} a épinglé un message", "{} pinned a message";
    sys_unpinned: "{} a désépinglé un message", "{} unpinned a message";
    sys_offered: "{} propose une conversation chiffrée", "{} offers an encrypted conversation";
    sys_started: "Conversation chiffrée à partir d'ici", "Encrypted conversation from here";
    sys_ended: "Fin du chiffrement. La conversation est en clair.", "End of encryption. The conversation is in clear.";
    sys_key: "La clé de sécurité de {} a changé", "The security key of {} has changed";
    sys_timer: "{} a changé les messages éphémères", "{} changed disappearing messages";
    sys_unknown: "Événement non géré par cette version", "Event not supported by this version";
    sys_from_instance: "Message de l'instance : {}", "Message from the instance: {}";
    // People.
    friends_all: "Mes amis", "My friends";
    friends_incoming: "Demandes reçues", "Received requests";
    friends_outgoing: "Demandes envoyées", "Sent requests";
    friends_blocked: "Personnes bloquées", "Blocked people";
    friend_add_label: "Nom d'utilisateur complet (nom#0000)", "Full username (name#0000)";
    friend_add: "Envoyer une demande", "Send a request";
    friend_sent: "Demande envoyée", "Request sent";
    friend_remove: "Retirer des amis", "Remove friend";
    friend_remove_confirm: "Retirer cette personne de tes amis ?", "Remove this person from your friends?";
    block: "Bloquer", "Block";
    block_confirm: "Bloquer cette personne ?", "Block this person?";
    unblock: "Débloquer", "Unblock";
    send_message: "Écrire un message", "Send a message";
    profile: "Profil", "Profile";
    bio: "Présentation", "About";
    mutual_friends: "Amis communs", "Mutual friends";
    mutual_servers: "Serveurs communs", "Mutual servers";
    online: "En ligne", "Online";
    idle: "Absent", "Away";
    focus: "Concentré", "Focus";
    busy: "Occupé", "Busy";
    invisible: "Invisible", "Invisible";
    presence_offline: "Hors ligne", "Offline";
    // Groups, channels and servers.
    channel_settings: "Réglages du salon", "Channel settings";
    server_settings: "Réglages du serveur", "Server settings";
    group_add: "Ajouter une personne", "Add a person";
    leave_group: "Quitter le groupe", "Leave the group";
    close_direct: "Fermer la conversation", "Close the conversation";
    delete_channel: "Supprimer le salon", "Delete the channel";
    leave_server: "Quitter le serveur", "Leave the server";
    delete_server: "Supprimer le serveur", "Delete the server";
    irreversible: "Cette action est définitive. Continuer ?", "This cannot be undone. Continue?";
    nsfw: "Contenu réservé aux adultes", "Adult content";
    new_channel: "Nouveau salon", "New channel";
    overview: "Général", "Overview";
    roles: "Rôles", "Roles";
    new_role: "Nouveau rôle", "New role";
    colour: "Couleur", "Colour";
    hoist: "Afficher ce rôle à part", "Show this role separately";
    permissions: "Permissions", "Permissions";
    everyone: "Tout le monde", "Everyone";
    allow: "Permettre", "Allow";
    inherit: "Hériter", "Inherit";
    deny: "Interdire", "Deny";
    categories: "Catégories", "Categories";
    new_category: "Nouvelle catégorie", "New category";
    category: "Catégorie", "Category";
    invites: "Invitations", "Invites";
    new_invite: "Créer une invitation", "Create an invite";
    bans: "Bannissements", "Bans";
    kick: "Expulser", "Kick";
    ban: "Bannir", "Ban";
    unban: "Lever le bannissement", "Unban";
    reason: "Raison", "Reason";
    nickname: "Surnom", "Nickname";
    timeout: "Exclure temporairement", "Time out";
    timeout_end: "Lever l'exclusion", "End the timeout";
    owner: "propriétaire", "owner";
    emojis: "Émojis", "Emojis";
    emoji_name: "Nom du nouvel émoji", "Name of the new emoji";
    emoji_add: "Choisir l'image et ajouter", "Choose the image and add";
    emoji_name_rule: "Un nom a de 1 à 32 caractères : lettres sans accent, chiffres et _.", "A name has 1 to 32 characters: letters without accents, digits and _.";
    role_up: "Monter ce rôle", "Move this role up";
    role_down: "Descendre ce rôle", "Move this role down";
    mark_all_read: "Marquer tout le serveur comme lu", "Mark the whole server as read";
    select: "Sélectionner", "Select";
    chosen_count: "Messages sélectionnés : {}", "Selected messages: {}";
    chosen_limit: "Maximum : {} messages à la fois.", "Maximum: {} messages at a time.";
    delete_chosen: "Supprimer la sélection", "Delete the selection";
    delete_chosen_confirm: "Supprimer ces messages pour tout le monde ? Nombre : {}", "Delete these messages for everyone? Number: {}";
    clear_reactions: "Retirer toutes les réactions", "Remove all reactions";
    clear_reactions_confirm: "Retirer toutes les réactions de ce message, pour tout le monde ?", "Remove all the reactions of this message, for everyone?";
    // Audit log.
    audit_log: "Journal", "Audit log";
    audit_older: "Entrées plus anciennes", "Older entries";
    audit_message_delete: "Message supprimé", "Message deleted";
    audit_message_bulk_delete: "Messages supprimés ensemble", "Messages deleted together";
    audit_message_pin: "Message épinglé", "Message pinned";
    audit_message_unpin: "Message désépinglé", "Message unpinned";
    audit_ban_create: "Bannissement", "Ban";
    audit_ban_delete: "Bannissement levé", "Ban lifted";
    audit_channel_create: "Salon créé", "Channel created";
    audit_channel_edit: "Salon modifié", "Channel edited";
    audit_channel_permissions: "Permissions du salon modifiées", "Channel permissions edited";
    audit_channel_delete: "Salon supprimé", "Channel deleted";
    audit_member_edit: "Membre modifié", "Member edited";
    audit_member_kick: "Membre expulsé", "Member kicked";
    audit_server_edit: "Serveur modifié", "Server edited";
    audit_role_edit: "Rôle modifié", "Role edited";
    audit_role_create: "Rôle créé", "Role created";
    audit_role_delete: "Rôle supprimé", "Role deleted";
    audit_roles_reorder: "Ordre des rôles modifié", "Order of the roles changed";
    audit_invite_create: "Invitation créée", "Invite created";
    audit_invite_delete: "Invitation supprimée", "Invite deleted";
    audit_webhook_create: "Webhook créé", "Webhook created";
    audit_webhook_delete: "Webhook supprimé", "Webhook deleted";
    audit_emoji_create: "Émoji ajouté", "Emoji added";
    audit_emoji_update: "Émoji renommé", "Emoji renamed";
    audit_emoji_delete: "Émoji supprimé", "Emoji deleted";
    audit_unknown: "Action non gérée par cette version", "Action not supported by this version";
    // New terms of the instance.
    policy_title: "L'instance change ses conditions.", "The instance changes its terms.";
    policy_date: "Date d'effet : {}", "Effective date: {}";
    policy_read: "Lire", "Read";
    policy_accept: "J'ai lu et j'accepte", "I have read and I accept";
    // Reports.
    report_title: "Signaler ce message", "Report this message";
    report_clear: "L'équipe de l'instance reçoit une copie de ce message et de ses voisins : jusqu'à 15 messages avant et 15 après.", "The team of the instance receives a copy of this message and of its neighbours: up to 15 messages before and 15 after.";
    report_encrypted: "Ce message est chiffré. Le signalement révèle en clair à l'équipe de l'instance :", "This message is encrypted. The report reveals this in clear to the team of the instance:";
    report_neighbours: "L'équipe reçoit aussi la version chiffrée de ce message et de ses voisins : jusqu'à 15 messages avant et 15 après. Elle ne peut pas les lire. Mais elle peut lire un voisin envoyé en clair, par exemple avant le chiffrement.", "The team also receives the encrypted version of this message and of its neighbours: up to 15 messages before and 15 after. It cannot read them. But it can read a neighbour sent in clear, for example before encryption.";
    report_nothing: "Aucun contenu déchiffré.", "No decrypted content.";
    report_comment: "Précisions", "Details";
    characters_left: "Caractères restants : {}", "Characters left: {}";
    report_send: "Envoyer le signalement", "Send the report";
    report_done: "Signalement envoyé", "Report sent";
    reason_none: "Autre raison", "Other reason";
    reason_illegal: "Contenu illégal", "Illegal content";
    reason_malware: "Programme malveillant", "Malware";
    reason_harassment: "Harcèlement", "Harassment";
    reason_spam: "Spam", "Spam";
    // Settings.
    set_general: "Général", "General";
    set_profile: "Mon profil", "My profile";
    set_account: "Compte Stoat", "Stoat account";
    set_sessions: "Sessions Stoat", "Stoat sessions";
    set_security: "Sécurité", "Security";
    set_network: "Réseau", "Network";
    set_devices: "Appareils", "Devices";
    set_backup: "Sauvegarde", "Backup";
    set_about: "À propos", "About";
    // Network.
    route: "Connexion à Stoat", "Connection to Stoat";
    route_direct: "Directe", "Direct";
    route_tor: "Par Tor", "Through Tor";
    route_socks5: "Par un autre proxy SOCKS5", "Through another SOCKS5 proxy";
    route_direct_hint: "L'instance voit ton adresse IP.", "The instance sees your IP address.";
    route_tor_hint: "Lance d'abord Tor. Avec Tor Browser, le port est 9150. Tor cache ton adresse IP à l'instance, mais pas ton compte ni tes horaires.", "Start Tor first. With Tor Browser, the port is 9150. Tor hides your IP address from the instance, but not your account or the times when you use it.";
    route_socks5_hint: "Le proxy voit ton adresse IP et les serveurs que tu contactes. TSStoat ne gère pas de mot de passe de proxy.", "The proxy sees your IP address and the servers that you contact. TSStoat does not support a proxy password.";
    route_closed: "Si le proxy ne répond pas, TSStoat reste hors ligne. Il ne repasse jamais en connexion directe.", "If the proxy does not answer, TSStoat stays offline. It never goes back to a direct connection.";
    route_address: "Adresse IP et port du proxy", "IP address and port of the proxy";
    route_locks: "Un changement verrouille le coffre. Le déverrouillage suivant utilise la nouvelle connexion. Les fichiers joints pas encore envoyés sont retirés.", "A change locks the vault. The next unlock uses the new connection. Attached files that are not sent yet are removed.";
    route_bad_address: "Donne une adresse IP et un port, par exemple 127.0.0.1:9050.", "Give an IP address and a port, for example 127.0.0.1:9050.";
    route_offline: "Vérifie que Tor ou ton proxy est lancé. Rien ne part en direct.", "Check that Tor or your proxy is running. Nothing leaves directly.";
    language: "Langue", "Language";
    theme: "Thème", "Theme";
    theme_system: "Comme le système", "Same as the system";
    theme_light: "Clair", "Light";
    theme_dark: "Sombre", "Dark";
    glass: "Effet verre", "Glass effect";
    glass_hint: "Les barres et les fenêtres laissent voir le fond. Coupe cet effet si le texte te gêne ou si ton ordinateur ralentit. TSStoat le coupe aussi quand ton système demande moins de transparence.", "The bars and the windows let the background show through. Turn it off if the text is hard to read or if your computer slows down. TSStoat also turns it off when your system asks for less transparency.";
    auto_lock: "Verrouillage après inactivité (minutes)", "Lock after inactivity (minutes)";
    notifications: "Notifications du système", "System notifications";
    notifications_denied: "Le navigateur refuse les notifications.", "The browser refuses notifications.";
    notification_content: "Montrer le contenu dans les notifications", "Show the content in notifications";
    notify_when: "Me prévenir pour", "Notify me about";
    notify_default: "Réglage par défaut", "Default setting";
    notify_all: "Tous les messages", "All messages";
    notify_mention: "Les mentions", "Mentions";
    notify_none: "Rien", "Nothing";
    notify_silence: "Silence", "Silence";
    notify_silence_forever: "Jusqu'à ce que je l'arrête", "Until I stop it";
    notify_silence_until: "Jusqu'au {}", "Until {}";
    notify_shared: "Stoat garde ces règles pour tous tes clients, et peut les lire. Les notifications s'activent dans les réglages de TSStoat.", "Stoat keeps these rules for all your clients, and can read them. Notifications are turned on in the settings of TSStoat.";
    notification_hidden: "Nouveau message", "New message";
    typing_clear: "Montrer quand j'écris, dans les conversations en clair", "Show when I type, in clear conversations";
    typing_encrypted: "Montrer quand j'écris, dans les conversations chiffrées", "Show when I type, in encrypted conversations";
    read_receipts: "Enregistrer sur Stoat ce que j'ai lu", "Record on Stoat what I have read";
    display_name: "Nom affiché", "Display name";
    status_text: "Statut", "Status";
    presence: "Présence", "Presence";
    avatar: "Image de profil", "Profile picture";
    avatar_remove: "Retirer l'image", "Remove the picture";
    username: "Nom d'utilisateur", "Username";
    username_change: "Changer le nom", "Change the username";
    username_new: "Nouveau nom d'utilisateur", "New username";
    username_hint: "Ce nom sert à te demander en ami. Stoat peut aussi changer les chiffres après le #.", "People use this name to send you a friend request. Stoat can also change the digits after the #.";
    email_change: "Changer l'e-mail", "Change the e-mail";
    email_new: "Nouvel e-mail", "New e-mail";
    email_hint: "Stoat peut envoyer un lien à la nouvelle adresse. L'ancienne reste active tant que tu n'as pas ouvert ce lien.", "Stoat can send a link to the new address. The old one stays active until you open this link.";
    email_done: "Demande acceptée. Regarde les messages de ta nouvelle adresse.", "Request accepted. Look at the mail of your new address.";
    password_change: "Changer le mot de passe", "Change the password";
    password_current: "Mot de passe Stoat actuel", "Current Stoat password";
    password_new: "Nouveau mot de passe Stoat", "New Stoat password";
    password_again: "Nouveau mot de passe, encore une fois", "New password, once more";
    password_hint: "C'est le mot de passe de ton compte Stoat, pas la phrase secrète du coffre. Tes autres sessions peuvent rester ouvertes : révoque-les si quelqu'un connaît l'ancien.", "This is the password of your Stoat account, not the passphrase of the vault. Your other sessions can stay open: revoke them if somebody knows the old one.";
    password_mismatch: "Les deux mots de passe sont différents.", "The two passwords are different.";
    password_done: "Mot de passe changé", "Password changed";
    totp_is_on: "activée", "on";
    totp_is_off: "désactivée", "off";
    totp_on: "Activer la vérification", "Turn on the verification";
    totp_off: "Désactiver la vérification", "Turn off the verification";
    totp_on_hint: "Stoat demandera un code de ton téléphone à chaque connexion. Il te faut une application d'authentification.", "Stoat will ask for a code of your telephone at each login. You need an authenticator application.";
    totp_off_hint: "Ton mot de passe suffira ensuite pour ouvrir ton compte.", "Your password will then be enough to open your account.";
    totp_app: "Ajoute le compte dans ton application", "Add the account to your application";
    totp_scan: "Scanne ce code avec ton application, ou copie la clé. Ne montre cet écran à personne.", "Scan this code with your application, or copy the key. Show this screen to nobody.";
    totp_qr: "QR code de la clé d'authentification", "QR code of the authentication key";
    totp_copy: "Copier la clé", "Copy the key";
    totp_finish: "Vérifier et activer", "Check and turn on";
    totp_done: "Vérification en deux étapes activée", "Two-step verification is on";
    codes: "Codes de récupération", "Recovery codes";
    codes_show: "Voir les codes", "Show the codes";
    codes_renew: "Créer de nouveaux codes", "Create new codes";
    codes_hint: "Chaque code remplace ton téléphone une seule fois.", "Each code replaces your telephone one time only.";
    codes_renew_hint: "Les anciens codes ne marcheront plus.", "The old codes will stop working.";
    codes_keep: "Garde ces codes hors de cet ordinateur. Sans eux, tu perds ton compte si tu perds ton téléphone. TSStoat ne les enregistre pas.", "Keep these codes away from this computer. Without them, you lose your account if you lose your telephone. TSStoat does not save them.";
    codes_copy: "Copier les codes", "Copy the codes";
    codes_lost: "Tes anciens codes de récupération ne marchent peut-être plus. Dans les réglages, ouvre Compte Stoat, puis clique sur « Voir les codes » et garde la nouvelle liste.", "Your old recovery codes may no longer work. In the settings, open Stoat account, then click Show the codes and keep the new list.";
    code_once: "Un code de récupération sert une seule fois, même si Stoat refuse ensuite le changement.", "A recovery code works one time only, even if Stoat then refuses the change.";
    code_used: "Ce code de récupération a peut-être déjà servi. Pour recommencer, prends le suivant.", "This recovery code may be used now. To try again, take the next one.";
    codes_saved: "J'ai gardé ces codes", "I have kept these codes";
    account_proof: "La vérification en deux étapes est active. Donne aussi un code.", "Two-step verification is on. Also give a code.";
    account_on_site: "Pour créer un compte, retrouver un mot de passe oublié ou supprimer ton compte, utilise le client officiel.", "To create an account, recover a forgotten password or delete your account, use the official client.";
    session_current: "session actuelle", "current session";
    session_revoke: "Révoquer", "Revoke";
    session_proof: "Stoat demande une preuve. Donne ton mot de passe, ou un code si ton compte a la vérification en deux étapes.", "Stoat asks for a proof. Give your password, or a code if your account has two-step verification.";
    session_revoke_others: "Révoquer toutes les autres", "Revoke all others";
    passphrase_change: "Changer la phrase secrète", "Change the passphrase";
    passphrase_current: "Phrase secrète actuelle", "Current passphrase";
    passphrase_new: "Nouvelle phrase secrète", "New passphrase";
    device_current: "cet appareil", "this device";
    device_retire: "Retirer", "Remove";
    device_retire_confirm: "Seulement pour un appareil que tu as encore, ou que personne ne peut ouvrir. Chaque contact l'apprend avec ton prochain message chiffré. Ensuite, cet appareil ne peut plus lire les nouveaux messages chiffrés. Continuer ?", "Only for a device that you still have, or that nobody can open. Each contact learns it with your next encrypted message. After that, this device cannot read new encrypted messages. Continue?";
    device_stolen: "Volé ou perdu", "Stolen or lost";
    device_revoke_confirm: "Un appareil volé connaît ta clé d'identité. La révocation crée une nouvelle identité et tes contacts seront prévenus. Continuer ?", "A stolen device knows your identity key. Revocation creates a new identity and your contacts will be warned. Continue?";
    device_link_new: "Lier cet appareil à un compte existant", "Link this device to an existing account";
    device_link_step1: "1. Copie ce texte sur l'ancien appareil :", "1. Copy this text to the old device:";
    device_link_step2: "2. Importe le paquet de liaison créé par l'ancien appareil :", "2. Import the link package that the old device created:";
    new_install_only: "Possible seulement sur une nouvelle installation, connectée au même compte Stoat, avant la première conversation chiffrée. Sinon, TSStoat refuse.", "Only possible on a new installation, connected to the same Stoat account, before the first encrypted conversation. If not, TSStoat refuses.";
    device_link_old: "Autoriser un nouvel appareil", "Allow a new device";
    device_link_recipient: "Texte affiché par le nouvel appareil", "Text shown by the new device";
    device_link_make: "Créer le paquet de liaison", "Create the link package";
    device_link_warn: "Transporte ce paquet toi-même. Ne l'envoie pas par Stoat. Un compte a 5 appareils au maximum.", "Carry this package yourself. Do not send it through Stoat. An account has 5 devices at most.";
    device_link_show: "Le nouvel appareil doit afficher exactement ces chiffres :", "The new device must show exactly these digits:";
    device_link_compare: "Compare ces chiffres avec ceux de l'ancien appareil. S'ils sont différents, quelqu'un a fabriqué ce paquet : annule.", "Compare these digits with those of the old device. If they are different, someone else made this package: cancel.";
    device_link_finish: "Les chiffres sont identiques, lier", "The digits are the same, link";
    backup_export: "Exporter une sauvegarde", "Export a backup";
    backup_contents: "La sauvegarde contient tes identités, tes contacts vérifiés, tes réglages et ton historique chiffré. Elle ne contient pas de session : après une restauration, tes échanges de clés recommencent.", "The backup holds your identities, your verified contacts, your settings and your encrypted history. It holds no session: after a restore, your key exchanges start again.";
    backup_passphrase: "Phrase secrète de la sauvegarde", "Passphrase of the backup";
    backup_import: "Restaurer une sauvegarde", "Restore a backup";
    backup_file: "Fichier de sauvegarde", "Backup file";
    backup_inspect: "Contrôler le fichier", "Check the file";
    backup_keep_devices: "Mes autres appareils marchent encore : les garder", "My other devices still work: keep them";
    backup_keep_devices_hint: "Sans cette option, les appareils de la sauvegarde sont retirés de ton compte.", "Without this option, the devices of the backup are removed from your account.";
    backup_valid: "Signature valide pour ce compte.", "Valid signature for this account.";
    backup_unknown_key: "La signature correspond au fichier, mais cette installation ne connaît pas encore la clé du compte. Elle ne prouve donc pas l'origine.", "The signature matches the file, but this installation does not know the account key yet. It does not prove the origin.";
    backup_summary: "{} messages", "{} messages";
    done: "Fait", "Done";
    // Errors.
    err_unauthorized: "Accès refusé. Ouvre l'interface depuis le programme.", "Access denied. Open the interface from the program.";
    err_bad_request: "Demande non valide.", "Invalid request.";
    err_locked: "Le coffre est verrouillé.", "The vault is locked.";
    err_wrong_passphrase: "Phrase secrète incorrecte.", "Wrong passphrase.";
    err_weak_passphrase: "Phrase secrète trop faible.", "Passphrase too weak.";
    err_vault_exists: "Un coffre existe déjà.", "A vault already exists.";
    err_not_logged_in: "Aucun compte connecté.", "No account connected.";
    err_invalid_credentials: "E-mail, mot de passe ou jeton incorrect.", "Wrong e-mail, password or token.";
    err_mfa_required: "Une vérification en deux étapes est nécessaire.", "Two-step verification is needed.";
    err_invalid_mfa: "Code incorrect.", "Wrong code.";
    err_weak_password: "Stoat refuse ce nouveau mot de passe : il est trop court ou trop connu.", "Stoat refuses this new password: it is too short or too common.";
    err_username_taken: "Ce nom est déjà pris.", "This name is already taken.";
    err_invalid_username: "Stoat refuse ce nom.", "Stoat refuses this name.";
    err_email_refused: "Stoat refuse cette adresse, ou ne peut pas lui écrire.", "Stoat refuses this address, or cannot write to it.";
    err_answer_lost: "Pas de réponse de Stoat. Le changement est peut-être fait : vérifie avant de recommencer.", "No answer from Stoat. The change may be done: check before you try again.";
    err_invalid_instance: "Cette adresse n'est pas une instance Stoat valide.", "This address is not a valid Stoat instance.";
    err_permission: "Tu n'as pas la permission.", "You do not have permission.";
    err_not_found: "Introuvable.", "Not found.";
    err_conflict: "L'état a changé. Vérifie et recommence.", "The state has changed. Check and try again.";
    err_privacy_mismatch: "L'état du chiffrement a changé. Rien n'est parti. Vérifie le badge et recommence.", "The encryption state has changed. Nothing was sent. Check the badge and try again.";
    err_send_blocked: "Envoi bloqué par la sécurité de la conversation. Rien n'est parti.", "Sending is blocked by the security of the conversation. Nothing was sent.";
    err_encryption: "Le chiffrement a échoué. Rien n'est parti.", "Encryption failed. Nothing was sent.";
    err_too_large: "Trop gros.", "Too large.";
    err_unsupported_file: "Type de fichier non géré.", "Unsupported file type.";
    err_rate_limited: "Trop de demandes. Attends un peu.", "Too many requests. Wait a moment.";
    err_offline: "Hors ligne.", "Offline.";
    err_proxy: "La connexion par le proxy a échoué. Vérifie que Tor ou ton proxy est lancé, et l'adresse de l'instance. Rien n'est parti en direct.", "The connection through the proxy failed. Check that Tor or your proxy is running, and the address of the instance. Nothing left directly.";
    err_account_unfinished: "Ton compte Stoat n'a pas encore de nom d'utilisateur. Finis l'inscription dans le client officiel, puis reviens.", "Your Stoat account has no user name yet. Finish the sign-up in the official client, then come back.";
    err_instance: "L'instance a refusé la demande.", "The instance refused the request.";
    err_unsupported: "Cette version ne gère pas cette fonction.", "This version does not support this function.";
    err_internal: "Erreur interne.", "Internal error.";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_have_the_same_placeholders() {
        for (key, fr, en) in ALL {
            assert!(!fr.is_empty() && !en.is_empty(), "{key}");
            assert_eq!(fr.matches("{}").count(), en.matches("{}").count(), "{key}");
            assert!(fr.matches("{}").count() <= 1, "{key}");
        }
    }

    /// The user guide writes the texts of the English interface in bold.
    #[test]
    fn the_guide_names_texts_that_exist() {
        let guide = include_str!("../../../docs/USER_GUIDE.md");
        let bold: Vec<_> = guide.split("**").skip(1).step_by(2).collect();
        assert!(bold.len() > 30);
        for text in bold {
            // "next" is emphasis, not a text of the interface.
            let known = text == "next" || ALL.iter().any(|(_, _, en)| text == *en);
            assert!(known, "{text}");
        }
    }
}
