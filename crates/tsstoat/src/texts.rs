//! Messages in the terminal, in French or in English.

pub struct Texts {
    pub opening: &'static str,
    pub reopen: &'static str,
    pub address: &'static str,
    pub cannot_open: &'static str,
    pub stop: &'static str,
    pub stopping: &'static str,
}

const FRENCH: Texts = Texts {
    opening: "TSStoat s'ouvre dans ton navigateur. Si rien ne s'ouvre, relance avec --no-open.",
    reopen: "Appuie sur Entrée pour ouvrir de nouveau l'interface.",
    address: "Ouvre cette adresse dans ton navigateur. Elle marche une seule fois, pendant 60 secondes. Ne la montre à personne :",
    cannot_open: "Le navigateur ne s'ouvre pas. Relance avec --no-open pour avoir l'adresse.",
    stop: "Appuie sur Ctrl+C pour arrêter.",
    stopping: "Arrêt de TSStoat…",
};

const ENGLISH: Texts = Texts {
    opening: "TSStoat opens in your browser. If nothing opens, start it again with --no-open.",
    reopen: "Press Enter to open the interface again.",
    address: "Open this address in your browser. It works once, for 60 seconds. Do not show it to anyone:",
    cannot_open: "The browser does not open. Start again with --no-open to get the address.",
    stop: "Press Ctrl+C to stop.",
    stopping: "TSStoat stops…",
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
