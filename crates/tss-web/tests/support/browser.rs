//! Drives an installed Chromium with the DevTools protocol. No npm.
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

/// The slowest machine of the CI needs more than 8 seconds to create a vault.
const PATIENCE: Duration = Duration::from_secs(30);

pub struct Browser {
    child: Child,
    _profile: tempfile::TempDir,
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    target: String,
    next_id: u64,
    /// Errors of the page, script failures and CSP refusals.
    pub problems: Vec<String>,
}

fn chromium() -> PathBuf {
    if let Some(path) = std::env::var_os("TSS_CHROMIUM") {
        return path.into();
    }
    [
        "/opt/pw-browsers/chromium",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/google-chrome",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|path| path.is_file())
    .expect("the browser test needs Chromium: install it, or set TSS_CHROMIUM to its path")
}

impl Browser {
    pub async fn start(width: u32, height: u32) -> Self {
        let profile = tempfile::tempdir().unwrap();
        let child = Command::new(chromium())
            .args([
                "--headless=new",
                "--remote-debugging-port=0",
                "--no-first-run",
                "--disable-gpu",
                "--disable-background-networking",
                "--accept-lang=fr",
                "--disable-component-update",
                "--disable-sync",
                "--disable-default-apps",
                // No other computer. Chromium asks Google if a password leaked, and its
                // warning then blocks the page.
                "--no-proxy-server",
                "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE localhost",
                // CI containers run as root, where the sandbox cannot start.
                "--no-sandbox",
            ])
            .arg(format!("--window-size={width},{height}"))
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let port_file = profile.path().join("DevToolsActivePort");
        let start = Instant::now();
        let address = loop {
            if let Ok(text) = std::fs::read_to_string(&port_file)
                && let Some((port, path)) = text.split_once('\n')
                && !path.is_empty()
            {
                break format!("ws://127.0.0.1:{port}{}", path.trim());
            }
            assert!(start.elapsed() < PATIENCE, "Chromium does not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let (socket, _) = connect_async(address).await.unwrap();
        let mut browser = Self {
            child,
            _profile: profile,
            socket,
            target: String::new(),
            next_id: 0,
            problems: Vec::new(),
        };
        browser.new_tab().await;
        browser.resize(width, height).await;
        browser
    }

    /// Continues in a new tab. The old one stays open.
    pub async fn new_tab(&mut self) {
        self.target.clear();
        let page = self
            .call("Target.createTarget", json!({"url": "about:blank"}))
            .await;
        let attached = self
            .call(
                "Target.attachToTarget",
                json!({"targetId": page["targetId"], "flatten": true}),
            )
            .await;
        self.target = attached["sessionId"].as_str().unwrap().to_owned();
        for domain in ["Page", "Runtime", "Log"] {
            self.call(&format!("{domain}.enable"), json!({})).await;
        }
    }

    pub async fn resize(&mut self, width: u32, height: u32) {
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width": width, "height": height, "deviceScaleFactor": 1, "mobile": false}),
        )
        .await;
    }

    /// The theme of the system: `light` or `dark`.
    /// The transparency is fixed too: some machines ask for less of it.
    pub async fn prefer(&mut self, theme: &str) {
        self.call(
            "Emulation.setEmulatedMedia",
            json!({"features": [
                {"name": "prefers-color-scheme", "value": theme},
                {"name": "prefers-reduced-transparency", "value": "no-preference"},
            ]}),
        )
        .await;
    }

    /// The system asks for less transparency.
    pub async fn prefer_opaque(&mut self) {
        self.call(
            "Emulation.setEmulatedMedia",
            json!({"features": [{"name": "prefers-reduced-transparency", "value": "reduce"}]}),
        )
        .await;
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let answer = self.try_call(method, params).await;
        answer.unwrap_or_else(|error| panic!("{method}: {error}"))
    }

    /// Gives the error of the browser, for example when the page changes meanwhile.
    async fn try_call(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        self.next_id += 1;
        let id = self.next_id;
        let mut request = json!({"id": id, "method": method, "params": params});
        if !self.target.is_empty() {
            request["sessionId"] = self.target.clone().into();
        }
        let text = Message::text(request.to_string());
        self.socket.send(text).await.unwrap();
        loop {
            let message = tokio::time::timeout(PATIENCE, self.socket.next())
                .await
                .unwrap_or_else(|_| panic!("no answer to {method}"))
                .unwrap()
                .unwrap();
            let Ok(text) = message.to_text() else {
                continue;
            };
            let Ok(mut value) = serde_json::from_str::<Value>(text) else {
                continue;
            };
            if value["id"] == id {
                let error = value["error"].take();
                return match error {
                    Value::Null => Ok(value["result"].take()),
                    error => Err(error),
                };
            }
            self.watch(&value);
        }
    }

    fn watch(&mut self, event: &Value) {
        let params = &event["params"];
        match event["method"].as_str() {
            Some("Runtime.exceptionThrown") => {
                self.problems.push(params["exceptionDetails"].to_string());
            }
            Some("Log.entryAdded") if params["entry"]["level"] == "error" => {
                self.problems.push(params["entry"].to_string());
            }
            Some("Runtime.consoleAPICalled") if params["type"] == "error" => {
                self.problems.push(params["args"].to_string());
            }
            _ => {}
        }
    }

    pub async fn open(&mut self, url: &str) {
        self.call("Page.navigate", json!({"url": url})).await;
    }

    /// Enters the frame of the page that shows another site, if it is there.
    pub async fn enter_frame(&mut self) -> bool {
        let all = self.call("Target.getTargets", json!({})).await;
        let targets = all["targetInfos"].as_array().unwrap();
        let Some(frame) = targets.iter().find(|target| target["type"] == "iframe") else {
            return false;
        };
        let attached = self
            .call(
                "Target.attachToTarget",
                json!({"targetId": frame["targetId"], "flatten": true}),
            )
            .await;
        self.target = attached["sessionId"].as_str().unwrap().to_owned();
        true
    }

    pub async fn eval(&mut self, script: &str) -> Value {
        let answer = self.try_eval(script).await;
        answer.unwrap_or_else(|error| panic!("{script}: {error}"))
    }

    async fn try_eval(&mut self, script: &str) -> Result<Value, Value> {
        let request = json!({"expression": script, "returnByValue": true, "awaitPromise": true});
        let mut answer = self.try_call("Runtime.evaluate", request).await?;
        assert!(
            answer["exceptionDetails"].is_null(),
            "{script}: {}",
            answer["exceptionDetails"]
        );
        Ok(answer["result"]["value"].take())
    }

    /// Waits until the script gives a true value, and returns it.
    pub async fn wait(&mut self, script: &str) -> Value {
        let start = Instant::now();
        loop {
            let value = match self.try_eval(script).await {
                Ok(value) => value,
                // The page is on its way to another address.
                Err(error) if error["message"] == "Inspected target navigated or closed" => {
                    Value::Null
                }
                Err(error) => panic!("{script}: {error}"),
            };
            if !matches!(value, Value::Null | Value::Bool(false)) && value != "" {
                return value;
            }
            if start.elapsed() > PATIENCE {
                self.screenshot("failure").await;
                let page = self.eval("document.body.innerText").await;
                panic!(
                    "never true: {script}\n{}\n{:#?}",
                    page.as_str().unwrap_or_default(),
                    self.problems
                );
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }

    pub async fn wait_text(&mut self, text: &str) {
        self.wait(&format!(
            "document.body?.innerText.includes({})",
            json!(text)
        ))
        .await;
    }

    /// Real mouse click on the first visible control with this name.
    pub async fn click(&mut self, name: &str) {
        let find = format!(
            "(() => {{
                const open = [...document.querySelectorAll('dialog[open]')].pop() ?? document;
                const all = open.querySelectorAll('button, a, summary, label, input, option');
                return [...all].find(e => {{
                    const label = e.getAttribute('aria-label') ?? e.innerText ?? '';
                    return label.trim().split('\\n').includes({name}) && e.getClientRects().length;
                }});
            }})()",
            name = json!(name)
        );
        self.click_on(&find).await;
    }

    pub async fn click_css(&mut self, selector: &str) {
        self.click_on(&format!("document.querySelector({})", json!(selector)))
            .await;
    }

    async fn click_on(&mut self, find: &str) {
        for _ in 0..5 {
            self.aim_and_click(find).await;
            if self.eval("window.clicked === true").await == true {
                return;
            }
            // The page drew the element again under the mouse. A person clicks again.
        }
        panic!("each click missed {find}");
    }

    async fn aim_and_click(&mut self, find: &str) {
        // No animation, and two equal positions in a row: the element does not
        // move any more. One of them alone is not enough on a loaded machine.
        let point = self
            .wait(&format!(
                "(async () => {{
                    const e = {find};
                    if (!e || e.disabled) return null;
                    if (document.getAnimations().some(a => a.playState === 'running')) return null;
                    e.scrollIntoView({{block: 'nearest'}});
                    const at = () => {{ const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }};
                    const first = at();
                    await new Promise(requestAnimationFrame);
                    const p = at();
                    if (p[0] !== first[0] || p[1] !== first[1]) return null;
                    const hit = document.elementFromPoint(p[0], p[1]);
                    if (!hit || !(e.contains(hit) || hit.contains(e))) return null;
                    window.clicked = false;
                    document.addEventListener('click', event => {{
                        const now = {find};
                        window.clicked = !!now && (now.contains(event.target) || event.target.contains(now));
                    }}, {{capture: true, once: true}});
                    return p;
                }})()"
            ))
            .await;
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            self.call(
                "Input.dispatchMouseEvent",
                json!({"type": kind, "x": point[0], "y": point[1], "button": "left", "clickCount": 1}),
            )
            .await;
        }
    }

    /// Puts the mouse on the last message, then clicks one of its tools. The
    /// timeline can still move, so it aims again until the tool is there.
    pub async fn tool(&mut self, name: &str) {
        let place = format!(
            "(() => {{
                const row = [...document.querySelectorAll('.message')].pop();
                const tool = row?.querySelector('.message-actions [aria-label={name}]');
                if (!tool) return null;
                const center = e => {{ const r = e.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }};
                const p = center(tool);
                return [center(row), p, tool.contains(document.elementFromPoint(p[0], p[1]))];
            }})()",
            name = json!(name)
        );
        let start = Instant::now();
        loop {
            let found = self.wait(&place).await;
            let (kinds, point): (&[&str], _) = if found[2] == true {
                (&["mousePressed", "mouseReleased"], &found[1])
            } else {
                (&["mouseMoved"], &found[0])
            };
            for kind in kinds {
                self.call(
                    "Input.dispatchMouseEvent",
                    json!({"type": kind, "x": point[0], "y": point[1], "button": "left", "clickCount": 1}),
                )
                .await;
            }
            if found[2] == true {
                return;
            }
            if start.elapsed() > PATIENCE {
                self.screenshot("failure").await;
                panic!("the tool {name} never shows: {found}");
            }
        }
    }

    /// Puts the mouse on an element, without a click.
    pub async fn hover(&mut self, css: &str) {
        let place = format!(
            "(() => {{
                const e = document.querySelector({css});
                if (!e) return null;
                e.scrollIntoView({{block: 'center'}});
                const r = e.getBoundingClientRect();
                return [r.x + r.width / 2, r.y + r.height / 2];
            }})()",
            css = json!(css)
        );
        let point = self.wait(&place).await;
        self.call(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseMoved", "x": point[0], "y": point[1]}),
        )
        .await;
        self.wait(&format!(
            "document.querySelector({}).matches(':hover')",
            json!(css)
        ))
        .await;
    }

    pub async fn insert(&mut self, text: &str) {
        self.call("Input.insertText", json!({"text": text})).await;
    }

    /// Clicks a field, found by the text of its label, then replaces its content.
    pub async fn fill(&mut self, label: &str, text: &str) {
        let find = format!(
            "[...([...document.querySelectorAll('dialog[open]')].pop() ?? document).querySelectorAll('.field')]
                .find(f => f.querySelector('span').innerText === {})?.querySelector('input, textarea')",
            json!(label)
        );
        self.click_on(&find).await;
        self.eval("document.activeElement.select()").await;
        self.insert(text).await;
    }

    pub async fn key(&mut self, key: &str) {
        let code = match key {
            "Enter" => 13,
            "Escape" => 27,
            "Tab" => 9,
            "ArrowUp" => 38,
            other => panic!("unknown key {other}"),
        };
        let mut down =
            json!({"type": "keyDown", "key": key, "code": key, "windowsVirtualKeyCode": code});
        if key == "Enter" {
            down["text"] = "\r".into();
        }
        self.call("Input.dispatchKeyEvent", down).await;
        self.call(
            "Input.dispatchKeyEvent",
            json!({"type": "keyUp", "key": key, "code": key, "windowsVirtualKeyCode": code}),
        )
        .await;
    }

    pub async fn choose_file(&mut self, selector: &str, name: &str, content: &str) {
        self.eval(&format!(
            "(() => {{
                const data = new DataTransfer();
                data.items.add(new File([{}], {}));
                const input = document.querySelector({});
                input.files = data.files;
                input.dispatchEvent(new Event('change', {{bubbles: true}}));
            }})()",
            json!(content),
            json!(name),
            json!(selector)
        ))
        .await;
    }

    /// Rules of WCAG 2.2 AA that a program can check. Gives the failures.
    pub async fn accessibility(&mut self) -> Vec<String> {
        if self.eval("typeof axe").await == "undefined" {
            self.eval(concat!(include_str!("../vendor/axe/axe.min.js"), "\n;0"))
                .await;
        }
        let found = self
            .eval(
                "document.getAnimations().forEach(a => a.finish());
                axe.run({
                    runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'],
                }).then(r => r.violations.flatMap(v =>
                    v.nodes.map(n => `${v.id} ${n.target} ${n.html.slice(0, 160)} ${n.failureSummary}`)))",
            )
            .await;
        serde_json::from_value(found).unwrap()
    }

    /// Saves a picture if `TSS_SCREENSHOTS` names a directory.
    pub async fn screenshot(&mut self, name: &str) {
        let Some(dir) = std::env::var_os("TSS_SCREENSHOTS") else {
            return;
        };
        let picture = self
            .call("Page.captureScreenshot", json!({"format": "png"}))
            .await;
        let bytes = decode_base64(picture["data"].as_str().unwrap());
        std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), bytes).unwrap();
    }
}

fn decode_base64(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0);
    for byte in text.bytes() {
        let Some(value) = ALPHABET.iter().position(|a| *a == byte) else {
            continue;
        };
        buffer = buffer << 6 | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    out
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
