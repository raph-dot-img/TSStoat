//! Small pieces shared by the screens. Builder syntax only (ADR 0202).
use crate::i18n::fill;
use crate::state::{Ui, ui};
use crate::text::{hue, initials, safe_name};
use leptos::either::Either;
use leptos::ev;
use leptos::html::{self, *};
use leptos::prelude::*;
use leptos::svg;
use tss_ipc::*;
use wasm_bindgen::{JsCast as _, JsValue};

/// Drawings on a 24 by 24 grid.
#[derive(Clone, Copy)]
pub enum Icon {
    Lock,
    LockCheck,
    Unlock,
    Warning,
    Send,
    Plus,
    Smile,
    Reply,
    Edit,
    Trash,
    Pin,
    Close,
    Gear,
    People,
    Menu,
    Search,
    Hash,
    Voice,
    Note,
    Clock,
    Flag,
    Copy,
    Home,
    File,
    Up,
    Down,
    Unfold,
    Check,
    Select,
    Clear,
}

impl Icon {
    const fn path(self) -> &'static str {
        match self {
            Self::Lock => "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
            Self::LockCheck => "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3M9.5 15.5l2 2 3.5-3.5",
            Self::Unlock => "M6 11h12v9H6zM8.5 11V7a3.5 3.5 0 0 1 6.8-1.2",
            Self::Warning => "M12 4 2.8 20h18.4zM12 10v4.5M12 17v.5",
            Self::Send => "M4 12 20 4l-5 16-3.5-6.5z",
            Self::Plus => "M12 5v14M5 12h14",
            Self::Smile => {
                "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M8.5 14.5a4.5 4.5 0 0 0 7 0M9 9.5v.5M15 9.5v.5"
            }
            Self::Reply => "M10 6 4 12l6 6M4 12h10a6 6 0 0 1 6 6",
            Self::Edit => "M4 20l1-4L16 5l3 3L8 19zM14 7l3 3",
            Self::Trash => "M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13",
            Self::Pin => "M9 4h6l-1 6 3 3H7l3-3zM12 13v7",
            Self::Close => "M6 6l12 12M18 6 6 18",
            Self::Gear => {
                "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.2 2.2M16.2 16.2l2.2 2.2M5.6 18.4l2.2-2.2M16.2 7.8l2.2-2.2"
            }
            Self::People => {
                "M9 5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7M3 20a6 6 0 0 1 12 0M16 5.5a3.5 3.5 0 0 1 0 6.5M17.5 14.5A6 6 0 0 1 21 20"
            }
            Self::Menu => "M4 7h16M4 12h16M4 17h16",
            Self::Search => "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14M16 16l4.5 4.5",
            Self::Hash => "M9 4 7 20M17 4l-2 16M4 9h16.5M3.5 15H20",
            Self::Voice => "M4 10v4h4l5 4V6l-5 4zM16.5 9a4 4 0 0 1 0 6",
            Self::Note => "M6 3h9l4 4v14H6zM9 11h7M9 15h7",
            Self::Clock => "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 7v5l3.5 2",
            Self::Flag => "M6 21V4h12l-3 4 3 4H6",
            Self::Copy => "M9 9h11v11H9zM5 15H4V4h11v1",
            Self::Home => "M4 11l8-7 8 7v9h-5v-6H9v6H4z",
            Self::Up => "M12 19V5M6 11l6-6 6 6",
            Self::Down => "M12 5v14M6 13l6 6 6-6",
            Self::Unfold => "M6 9l6 6 6-6",
            Self::Check => "M4 12.5l5 5L20 6.5",
            Self::Select => "M5 5h14v14H5zM8.5 12l2.5 2.5 4.5-5",
            Self::Clear => "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M9 9l6 6M15 9l-6 6",
            Self::File => "M6 3h8l4 4v14H6zM14 3v4h4",
        }
    }
}

pub fn icon(kind: Icon) -> impl IntoView {
    svg::svg()
        .attr("viewBox", "0 0 24 24")
        .attr("aria-hidden", "true")
        .attr("class", "icon")
        .child(svg::path().attr("d", kind.path()))
}

/// Button with a drawing only. The label is for screen readers and as a tip.
pub fn icon_button(
    kind: Icon,
    label: impl Fn() -> &'static str + Copy + Send + Sync + 'static,
    action: impl FnMut() + 'static,
) -> impl IntoView {
    let mut action = action;
    button()
        .r#type("button")
        .class("icon-button")
        .aria_label(label)
        .title(label)
        .on(ev::click, move |_| action())
        .child(icon(kind))
}

#[derive(Clone, Copy)]
pub enum Tone {
    Primary,
    Plain,
    Danger,
}

pub fn text_button(
    style: Tone,
    label: impl Fn() -> &'static str + Send + 'static,
    action: impl FnMut() + 'static,
) -> HtmlElement<
    html::Button,
    impl leptos::tachys::html::attribute::Attribute,
    impl leptos::tachys::view::RenderHtml,
> {
    let mut action = action;
    button()
        .r#type("button")
        .class(match style {
            Tone::Primary => "button primary",
            Tone::Plain => "button",
            Tone::Danger => "button danger",
        })
        .on(ev::click, move |_| action())
        .child(label)
}

pub fn submit(label: impl Fn() -> &'static str + Send + 'static, busy: RwSignal<bool>) -> AnyView {
    button()
        .r#type("submit")
        .class("button primary")
        .disabled(move || busy.get())
        .child(label)
        .into_any()
}

/// Labelled text input bound to a signal.
pub fn field(
    label_text: impl Fn() -> &'static str + Send + 'static,
    kind: &'static str,
    value: RwSignal<String>,
) -> AnyView {
    // The browser does not fill in a saved password of another site. It can still
    // offer to save this one: THREAT_MODEL.md says so.
    let complete = if kind == "password" {
        "new-password"
    } else {
        "off"
    };
    label()
        .class("field")
        .child((
            span().child(label_text),
            input()
                .r#type(kind)
                .attr("autocomplete", complete)
                .attr("spellcheck", "false")
                .attr("autocapitalize", "off")
                .prop("value", value)
                .on(ev::input, move |e| value.set(event_target_value(&e))),
        ))
        .into_any()
}

pub fn text_area(
    label_text: impl Fn() -> &'static str + Send + 'static,
    value: RwSignal<String>,
) -> AnyView {
    label()
        .class("field")
        .child((
            span().child(label_text),
            textarea()
                .rows("3")
                .prop("value", value)
                .on(ev::input, move |e| value.set(event_target_value(&e))),
        ))
        .into_any()
}

/// With a limit, in characters, and the count of those that are left.
pub fn short_text_area(
    label_text: impl Fn() -> &'static str + Send + 'static,
    value: RwSignal<String>,
    limit: usize,
) -> AnyView {
    let ui = ui();
    let left = move || limit.saturating_sub(value.with(|v| v.chars().count()));
    label()
        .class("field")
        .child((
            span().child(label_text),
            textarea()
                .rows("3")
                .maxlength(limit.to_string())
                .prop("value", value)
                .on(ev::input, move |e| value.set(event_target_value(&e))),
            span()
                .class("hint")
                .child(move || fill(ui.texts().characters_left, left())),
        ))
        .into_any()
}

pub fn toggle(
    label_text: impl Fn() -> &'static str + Send + 'static,
    value: impl Fn() -> bool + Send + Sync + 'static,
    change: impl Fn(bool) + 'static,
) -> AnyView {
    label()
        .class("toggle")
        .child((
            input()
                .r#type("checkbox")
                .prop("checked", value)
                .on(ev::change, move |e| change(event_target_checked(&e))),
            span().child(label_text),
        ))
        .into_any()
}

/// Choice in a closed list. `options` gives the value and its text.
pub fn choice(
    label_text: impl Fn() -> &'static str + Send + 'static,
    options: impl Fn() -> Vec<(String, String)> + Send + 'static,
    value: impl Fn() -> String + Send + Sync + Copy + 'static,
    change: impl Fn(String) + 'static,
) -> AnyView {
    label()
        .class("field")
        .child((
            span().child(label_text),
            select()
                .on(ev::change, move |e| change(event_target_value(&e)))
                .child(move || {
                    options()
                        .into_iter()
                        .map(|(key, text)| {
                            let this = key.clone();
                            option()
                                .value(key)
                                .prop("selected", move || value() == this)
                                .child(text)
                        })
                        .collect_view()
                }),
        ))
        .into_any()
}

/// Form that never leaves the page: the CSP also forbids it.
pub fn form_view(on_submit: impl Fn() + 'static, content: impl IntoView + 'static) -> AnyView {
    form()
        .class("form")
        .on(ev::submit, move |e| {
            e.prevent_default();
            on_submit();
        })
        .child(content.into_any())
        .into_any()
}

/// A name chosen by someone else, with a mark if it tries to deceive.
pub fn name_view(raw: &str) -> impl IntoView + use<> {
    let ui = ui();
    let name = safe_name(raw);
    bdi().class("name").child((
        name.text,
        name.suspicious.then(|| {
            span()
                .class("suspicious")
                .role("img")
                .title(ui.t(|t| t.suspicious_text))
                .aria_label(ui.t(|t| t.suspicious_text))
                .child(icon(Icon::Warning))
        }),
    ))
}

/// The 60 digits of a fingerprint, by groups of five.
pub fn digits_view(digits: &str) -> AnyView {
    p().class("safety-digits")
        .child(
            digits
                .as_bytes()
                .chunks(5)
                .map(|group| span().child(String::from_utf8_lossy(group).into_owned()))
                .collect_view(),
        )
        .into_any()
}

pub fn user_name(id: UserId, server: Option<ServerId>) -> impl IntoView {
    let ui = ui();
    let name = Memo::new(move |_| ui.name_in(&id, server.as_ref()));
    move || name_view(&name.get())
}

/// Round picture, or the initials on a colour.
pub fn round_picture(
    media: impl Fn() -> Option<MediaRef> + Send + Sync + 'static,
    name: impl Fn() -> String + Send + Sync + 'static,
    seed: String,
    class: &'static str,
) -> AnyView {
    let ui = ui();
    let media = Memo::new(move |_| media());
    let name = Memo::new(move |_| name());
    let hue = format!("{class} hue-{}", hue(&seed));
    span()
        .class(hue)
        .aria_hidden("true")
        .child(move || {
            let url = media.get().and_then(|media| ui.picture(&media).get());
            match url {
                Some(url) => Either::Left(img().src(url.as_str().to_owned()).alt("")),
                // A drawing made by the style sheet, not a text of the page.
                None => Either::Right(
                    span()
                        .class("initials")
                        .attr("data-initials", initials(&name.get())),
                ),
            }
        })
        .into_any()
}

pub fn presence_text(ui: Ui, presence: Presence) -> &'static str {
    let t = ui.texts();
    match presence {
        Presence::Online => t.online,
        Presence::Idle => t.idle,
        Presence::Focus => t.focus,
        Presence::Busy => t.busy,
        Presence::Invisible => t.invisible,
        Presence::Offline => t.presence_offline,
    }
}

const fn presence_class(presence: Presence) -> &'static str {
    match presence {
        Presence::Online => "presence online",
        Presence::Idle => "presence idle",
        Presence::Focus => "presence focus",
        Presence::Busy => "presence busy",
        Presence::Invisible | Presence::Offline => "presence offline",
    }
}

pub fn avatar(id: UserId, with_presence: bool) -> AnyView {
    let ui = ui();
    let user = Memo::new({
        let id = id.clone();
        move |_| ui.user(&id)
    });
    let seed = id.as_str().to_owned();
    span()
        .class("avatar-box")
        .child((
            round_picture(
                move || user.with(|u| u.as_ref()?.avatar.clone()),
                move || {
                    user.with(|u| {
                        u.as_ref()
                            .map(|u| u.shown_name().to_owned())
                            .unwrap_or_default()
                    })
                },
                seed,
                "avatar",
            ),
            with_presence.then(|| {
                let presence =
                    move || user.with(|u| u.as_ref().map_or(Presence::Offline, |u| u.presence));
                span()
                    .class(move || presence_class(presence()))
                    .role("img")
                    .aria_label(move || presence_text(ui, presence()))
                    .title(move || presence_text(ui, presence()))
            }),
        ))
        .into_any()
}

/// Date and time in the language of the interface.
pub fn date_time(ui: Ui, at: TimestampMs) -> String {
    let date = js_sys::Date::new(&JsValue::from_f64(at as f64));
    date.to_locale_string(locale(ui), &JsValue::UNDEFINED)
        .into()
}

pub fn date_only(ui: Ui, at: TimestampMs) -> String {
    let date = js_sys::Date::new(&JsValue::from_f64(at as f64));
    let options = js_sys::Object::new();
    for (key, value) in [
        ("weekday", "long"),
        ("day", "numeric"),
        ("month", "long"),
        ("year", "numeric"),
    ] {
        let _ = js_sys::Reflect::set(&options, &key.into(), &value.into());
    }
    date.to_locale_date_string(locale(ui), &options).into()
}

pub fn time_only(at: TimestampMs) -> String {
    let date = js_sys::Date::new(&JsValue::from_f64(at as f64));
    format!("{:02}:{:02}", date.get_hours(), date.get_minutes())
}

fn locale(ui: Ui) -> &'static str {
    if ui.french() { "fr-FR" } else { "en-GB" }
}

/// Copies text. `web-sys` has no stable clipboard type, so this goes through
/// the JavaScript object.
pub fn copy(ui: Ui, text: &str) {
    let clipboard = js_sys::Reflect::get(&window().navigator(), &"clipboard".into());
    let done = clipboard.and_then(|clipboard| {
        let write: js_sys::Function =
            js_sys::Reflect::get(&clipboard, &"writeText".into())?.dyn_into()?;
        write.call1(&clipboard, &text.into())
    });
    if done.is_ok() {
        ui.toast(ui.texts().copied, false);
    }
}

/// Saves a blob under the name that the sender gave, without its path.
pub fn save_file(url: &str, name: &str) {
    if let Ok(element) = document().create_element("a")
        && let Ok(link) = element.dyn_into::<web_sys::HtmlAnchorElement>()
    {
        link.set_href(url);
        link.set_download(&safe_name(name).text.replace(['/', '\\'], "_"));
        link.click();
    }
}

/// Files of a file input, which is then emptied.
pub fn take_files(event: &web_sys::Event) -> Vec<web_sys::File> {
    let input: web_sys::HtmlInputElement = event_target(event);
    let files = input.files().map(|l| list_files(&l)).unwrap_or_default();
    input.set_value("");
    files
}

pub fn list_files(list: &web_sys::FileList) -> Vec<web_sys::File> {
    (0..list.length()).filter_map(|i| list.get(i)).collect()
}

/// Button that opens the file chooser of the system.
pub fn file_button(
    label_text: impl Fn() -> &'static str + Send + 'static,
    accept: &'static str,
    chosen: impl Fn(web_sys::File) + 'static,
) -> AnyView {
    label()
        .class("button file-button")
        .child((
            span().child(label_text),
            input()
                .r#type("file")
                .accept(accept)
                .class("visually-hidden")
                .on(ev::change, move |e| {
                    if let Some(file) = take_files(&e).pop() {
                        chosen(file);
                    }
                }),
        ))
        .into_any()
}
