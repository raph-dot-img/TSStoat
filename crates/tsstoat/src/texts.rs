//! Messages in the terminal, in French or in English.

pub struct Texts {
    pub opening: &'static str,
    pub reopen: &'static str,
    pub address: &'static str,
    pub cannot_open: &'static str,
    pub stop: &'static str,
    pub stopping: &'static str,
    /// Before the address that the search for a new version contacts.
    pub contacting: &'static str,
    /// Before the address of the proxy.
    pub through: &'static str,
    /// Before a direct connection that no option asked for, and its question.
    pub direct_warning: &'static str,
    pub type_yes_direct: &'static str,
    pub direct_no_terminal: &'static str,
    pub nothing_sent: &'static str,
    pub latest: &'static str,
    pub available: &'static str,
    /// Before the path of the program.
    pub replace: &'static str,
    /// The only answer that replaces the program, and the sentence that asks for it.
    pub yes: &'static str,
    pub type_yes: &'static str,
    pub no_terminal: &'static str,
    pub unchanged: &'static str,
    /// Before the path of the previous program.
    pub installed: &'static str,
    pub vault_passphrase: &'static str,
    pub backup_passphrase: &'static str,
    pub again: &'static str,
    /// Before the path of the backup.
    pub backup_made: &'static str,
    /// Before the instance and the user.
    pub backup_account: &'static str,
    /// Before the number of messages.
    pub backup_messages: &'static str,
    pub backup_unknown_key: &'static str,
    pub type_yes_import: &'static str,
    pub backup_restored: &'static str,
}

const FRENCH: Texts = Texts {
    opening: "TSStoat s'ouvre dans ton navigateur. Si rien ne s'ouvre, relance avec --no-open.",
    reopen: "Appuie sur Entrée pour ouvrir de nouveau l'interface.",
    address: "Ouvre cette adresse dans ton navigateur. Elle marche une seule fois, pendant 60 secondes. Ne la montre à personne :",
    cannot_open: "Le navigateur ne s'ouvre pas. Relance avec --no-open pour avoir l'adresse.",
    stop: "Appuie sur Ctrl+C pour arrêter.",
    stopping: "Arrêt de TSStoat…",
    contacting: "Connexion à",
    through: "Par le proxy :",
    direct_warning: "Cette commande contacte GitHub directement, même si l'interface utilise Tor ou un proxy. GitHub verra ton adresse IP. Pour passer par Tor, relance avec --tor.",
    type_yes_direct: "Écris « oui » pour te connecter directement : ",
    direct_no_terminal: "Sans terminal, choisis avec --tor, --proxy=<adresse> ou --direct.",
    nothing_sent: "Aucune connexion n'a eu lieu.",
    latest: "Tu as la dernière version :",
    available: "Nouvelle version, avec une signature valide :",
    replace: "Programme à remplacer :",
    yes: "oui",
    type_yes: "Écris « oui » pour le remplacer : ",
    no_terminal: "Lance cette commande dans un terminal pour installer la nouvelle version.",
    unchanged: "Rien n'a changé.",
    installed: "La nouvelle version est installée. L'ancien programme est ici :",
    vault_passphrase: "Phrase secrète du coffre : ",
    backup_passphrase: "Phrase secrète de la sauvegarde : ",
    again: "Écris-la de nouveau : ",
    backup_made: "La sauvegarde est ici :",
    backup_account: "Compte de la sauvegarde :",
    backup_messages: "Messages dans la sauvegarde :",
    backup_unknown_key: "Attention : rien ne prouve qui a créé ce fichier. Continue seulement si tu l'as créé toi-même.",
    type_yes_import: "Écris « oui » pour restaurer cette sauvegarde : ",
    backup_restored: "La sauvegarde est restaurée. Tes échanges de clés recommencent.",
};

const ENGLISH: Texts = Texts {
    opening: "TSStoat opens in your browser. If nothing opens, start it again with --no-open.",
    reopen: "Press Enter to open the interface again.",
    address: "Open this address in your browser. It works once, for 60 seconds. Do not show it to anyone:",
    cannot_open: "The browser does not open. Start again with --no-open to get the address.",
    stop: "Press Ctrl+C to stop.",
    stopping: "TSStoat stops…",
    contacting: "Contacting",
    through: "Through the proxy:",
    direct_warning: "This command contacts GitHub directly, even if the interface uses Tor or a proxy. GitHub will see your IP address. To use Tor, run it again with --tor.",
    type_yes_direct: "Type \"yes\" to connect directly: ",
    direct_no_terminal: "Without a terminal, choose with --tor, --proxy=<address> or --direct.",
    nothing_sent: "No connection was made.",
    latest: "You have the latest version:",
    available: "New version, with a valid signature:",
    replace: "Program to replace:",
    yes: "yes",
    type_yes: "Type \"yes\" to replace it: ",
    no_terminal: "Run this command in a terminal to install the new version.",
    unchanged: "Nothing changed.",
    installed: "The new version is installed. The previous program is here:",
    vault_passphrase: "Passphrase of the vault: ",
    backup_passphrase: "Passphrase of the backup: ",
    again: "Type it again: ",
    backup_made: "The backup is here:",
    backup_account: "Account of the backup:",
    backup_messages: "Messages in the backup:",
    backup_unknown_key: "Warning: nothing proves who made this file. Continue only if you made it yourself.",
    type_yes_import: "Type \"yes\" to restore this backup: ",
    backup_restored: "The backup is restored. Your key exchanges start again.",
};

/// Language of the terminal. The interface has its own setting.
pub fn texts() -> &'static Texts {
    let language = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty());
    if language.is_some_and(|value| value.starts_with("fr")) {
        &FRENCH
    } else {
        &ENGLISH
    }
}
