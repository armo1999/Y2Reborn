//! Wi-Fi sign-in pages (captive portals): finds whether the network sends the player to a page
//! before the internet, reads that page's forms, buttons and links as plain rows, and sends the
//! one the listener picks. Nothing is ever pressed on its own: the listener chooses every step.
//! Pages that need a full browser (scripts) are saved so they can be looked at on a computer.
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CURL: &str = "/usr/bin/curl";
/// Answers 204 with no body when the internet is open; a sign-in page answers anything else.
pub const PROBE: &str = "http://connectivitycheck.gstatic.com/generate_204";
const JAR: &str = "/run/reborn/portal-cookies.txt";
const AGENT: &str = "Mozilla/5.0 (Linux; Y2Reborn) AppleWebKit/537.36 (KHTML, like Gecko)";
const MAX_PAGE: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    /// The internet is open.
    Online,
    /// A sign-in page stands in the way, at this address.
    Portal(String),
    /// No answer at all.
    Offline(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FieldKind {
    #[default]
    Text,
    Hidden,
    Checkbox,
    Password,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub kind: FieldKind,
    /// What is sent: the typed text, or a checkbox's value.
    pub value: String,
    /// What the page calls it.
    pub label: String,
    /// A checkbox starts ticked.
    pub checked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Button {
    /// Sent with its value when it has a name.
    pub name: String,
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Form {
    /// Absolute address the form goes to.
    pub action: String,
    pub post: bool,
    pub fields: Vec<Field>,
    pub buttons: Vec<Button>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub href: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// Where the page ended up after redirects.
    pub url: String,
    pub title: String,
    pub forms: Vec<Form>,
    /// Links that look like a way through (Accept, Connect, Continue…) first.
    pub links: Vec<Link>,
    pub html: String,
}

impl Page {
    /// Nothing on it can be pressed without a full browser.
    pub fn needs_browser(&self) -> bool {
        self.forms.iter().all(|f| f.buttons.is_empty()) && self.links.is_empty()
    }
}

fn curl(args: &[&str], body: Option<&str>) -> Result<(u16, String, Vec<u8>), String> {
    if let Some(dir) = Path::new(JAR).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut child = Command::new(CURL)
        .args(["-sS", "--proto", "=http,https", "--max-time", "15"])
        .args(["--connect-timeout", "8", "-A", AGENT, "-c", JAR, "-b", JAR])
        .args(["-w", "\n%{http_code} %{url_effective} %{redirect_url}"])
        .args(args)
        .args(if body.is_some() {
            &["--data-binary", "@-"][..]
        } else {
            &[][..]
        })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        if let Some(body) = body {
            let _ = stdin.write_all(body.as_bytes());
        }
    }
    let mut out = vec![];
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.by_ref().take(MAX_PAGE).read_to_end(&mut out);
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let split = out.iter().rposition(|&b| b == b'\n').unwrap_or(0);
    let tail = String::from_utf8_lossy(&out[(split + 1).min(out.len())..]).into_owned();
    let mut parts = tail.split(' ');
    let code = parts
        .next()
        .and_then(|c| c.trim().parse::<u16>().ok())
        .unwrap_or(0);
    if code == 0 {
        return Err(format!(
            "No answer from the network (curl {})",
            status.code().unwrap_or(-1)
        ));
    }
    let effective = parts.next().unwrap_or("").trim().to_owned();
    let redirect = parts.next().unwrap_or("").trim().to_owned();
    out.truncate(split);
    let place = if redirect.is_empty() {
        effective
    } else {
        redirect
    };
    Ok((code, place, out))
}

/// Is the internet open, or does a sign-in page stand in the way?
pub fn probe() -> Probe {
    match curl(&[PROBE], None) {
        Ok((204, _, _)) => Probe::Online,
        Ok((300..=399, to, _)) if !to.is_empty() => Probe::Portal(to),
        Ok((_, _, _)) => Probe::Portal(PROBE.to_owned()),
        Err(e) => Probe::Offline(e),
    }
}

/// Open a sign-in page, following its redirects.
pub fn fetch(url: &str) -> Result<Page, String> {
    let (_, at, html) = curl(&["-L", "--max-redirs", "6", url], None)?;
    let html = String::from_utf8_lossy(&html).into_owned();
    let at = if at.is_empty() { url.to_owned() } else { at };
    Ok(parse(&html, &at))
}

/// Send `form` as if `button` was pressed, with the fields as they stand; the page that comes
/// back is returned (often a "You're connected" page or the next step).
pub fn submit(form: &Form, button: Option<&Button>) -> Result<Page, String> {
    let mut pairs: Vec<(String, String)> = vec![];
    for f in &form.fields {
        if f.name.is_empty() || (f.kind == FieldKind::Checkbox && !f.checked) {
            continue;
        }
        pairs.push((f.name.clone(), f.value.clone()));
    }
    if let Some(b) = button.filter(|b| !b.name.is_empty()) {
        pairs.push((b.name.clone(), b.value.clone()));
    }
    let body = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let (_, at, html) = if form.post {
        curl(
            &[
                "-L",
                "--max-redirs",
                "6",
                "-H",
                "Content-Type: application/x-www-form-urlencoded",
                &form.action,
            ],
            Some(&body),
        )?
    } else {
        let sep = if form.action.contains('?') { '&' } else { '?' };
        let url = format!("{}{sep}{body}", form.action);
        curl(&["-L", "--max-redirs", "6", &url], None)?
    };
    let html = String::from_utf8_lossy(&html).into_owned();
    Ok(parse(&html, if at.is_empty() { &form.action } else { &at }))
}

/// Follow a link on the page.
pub fn follow(link: &Link) -> Result<Page, String> {
    fetch(&link.href)
}

/// Keep the page on storage, for a look on a computer: `Wi-Fi/sign-in-page.html`.
pub fn save(page: &Page, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let root = roots
        .iter()
        .find(|r| r.is_dir())
        .ok_or("No storage to save to")?;
    let dir = root.join("Wi-Fi");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("sign-in-page.html");
    let text = format!("<!-- {} -->\n{}", page.url, page.html);
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path)
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------- reading the page

/// An address on the page made absolute against where the page is.
pub fn resolve(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_owned();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("http", base));
    let host_end = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..host_end];
    if let Some(r) = href.strip_prefix("//") {
        return format!("{scheme}://{r}");
    }
    if href.starts_with('/') {
        return format!("{scheme}://{host}{href}");
    }
    let path = &rest[host_end..];
    let path = path.split(['?', '#']).next().unwrap_or("");
    if href.is_empty() {
        return base.to_owned();
    }
    if href.starts_with('?') {
        return format!("{scheme}://{host}{path}{href}");
    }
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    let dir = if dir.is_empty() { "/" } else { dir };
    format!("{scheme}://{host}{dir}{href}")
}

fn entities(s: &str) -> String {
    let mut out = s
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    out = out.replace("&amp;", "&");
    out
}

fn squash(s: &str) -> String {
    entities(&s.split_whitespace().collect::<Vec<_>>().join(" "))
}

struct Tag {
    name: String,
    closing: bool,
    attrs: Vec<(String, String)>,
    /// Byte offset just after the tag.
    end: usize,
}

impl Tag {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

fn tags(html: &str) -> Vec<Tag> {
    let b = html.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while let Some(off) = html[i..].find('<') {
        let start = i + off;
        if html[start..].starts_with("<!--") {
            i = html[start..].find("-->").map_or(b.len(), |e| start + e + 3);
            continue;
        }
        let Some(close) = html[start..].find('>') else {
            break;
        };
        let end = start + close + 1;
        let inner = &html[start + 1..end - 1];
        let closing = inner.starts_with('/');
        let inner = inner.trim_start_matches('/');
        let name_end = inner
            .find(|c: char| c.is_whitespace() || c == '/')
            .unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        let tag = Tag {
            attrs: attrs(&inner[name_end..]),
            name: name.clone(),
            closing,
            end,
        };
        i = end;
        // Script and style bodies are not page text.
        if !closing && (name == "script" || name == "style") {
            let close = format!("</{name}");
            i = html[end..]
                .to_ascii_lowercase()
                .find(&close)
                .map_or(b.len(), |e| end + e);
        }
        out.push(tag);
    }
    out
}

fn attrs(s: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        while i < c.len() && (c[i].is_whitespace() || c[i] == '/') {
            i += 1;
        }
        let start = i;
        while i < c.len() && !c[i].is_whitespace() && c[i] != '=' && c[i] != '/' {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let key: String = c[start..i].iter().collect::<String>().to_ascii_lowercase();
        while i < c.len() && c[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < c.len() && c[i] == '=' {
            i += 1;
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            if i < c.len() && (c[i] == '"' || c[i] == '\'') {
                let q = c[i];
                i += 1;
                let vs = i;
                while i < c.len() && c[i] != q {
                    i += 1;
                }
                value = c[vs..i].iter().collect();
                i += 1;
            } else {
                let vs = i;
                while i < c.len() && !c[i].is_whitespace() {
                    i += 1;
                }
                value = c[vs..i].iter().collect();
            }
        }
        out.push((key, entities(&value)));
    }
    out
}

/// Plain text from `from` up to the next tag named one of `until` (or 80 characters).
fn text_until(html: &str, tags: &[Tag], from: usize, until: &[&str]) -> String {
    let stop = tags
        .iter()
        .find(|t| t.end > from && until.contains(&t.name.as_str()))
        .map_or(html.len(), |t| html[..t.end].rfind('<').unwrap_or(t.end));
    let mut text = String::new();
    let mut inside = false;
    for ch in html[from..stop.max(from)].chars() {
        match ch {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => text.push(c),
            _ => {}
        }
    }
    let t = squash(&text);
    t.chars().take(80).collect()
}

const WAYS_THROUGH: [&str; 10] = [
    "accept", "agree", "connect", "continue", "login", "log in", "sign in", "start", "free", "ok",
];

pub fn parse(html: &str, base: &str) -> Page {
    let all = tags(html);
    let mut page = Page {
        url: base.to_owned(),
        html: html.to_owned(),
        ..Default::default()
    };
    if let Some(t) = all.iter().find(|t| t.name == "title" && !t.closing) {
        page.title = text_until(html, &all, t.end, &["title"]);
    }
    let labels: Vec<(String, String)> = all
        .iter()
        .filter(|t| t.name == "label" && !t.closing)
        .filter_map(|t| {
            Some((
                t.attr("for")?.to_owned(),
                text_until(html, &all, t.end, &["label"]),
            ))
        })
        .collect();
    let mut current: Option<Form> = None;
    let mut forms = vec![];
    let mut links = vec![];
    for t in &all {
        match (t.name.as_str(), t.closing) {
            ("form", false) => {
                if let Some(f) = current.take() {
                    forms.push(f);
                }
                current = Some(Form {
                    action: resolve(base, t.attr("action").unwrap_or("")),
                    post: t
                        .attr("method")
                        .is_some_and(|m| m.eq_ignore_ascii_case("post")),
                    ..Default::default()
                });
            }
            ("form", true) => {
                if let Some(f) = current.take() {
                    forms.push(f);
                }
            }
            ("input", false) => {
                let kind = t.attr("type").unwrap_or("text").to_ascii_lowercase();
                let name = t.attr("name").unwrap_or("").to_owned();
                let value = t.attr("value").unwrap_or("").to_owned();
                let form = current.get_or_insert_with(|| Form {
                    action: base.to_owned(),
                    ..Default::default()
                });
                let label = t
                    .attr("id")
                    .and_then(|id| labels.iter().find(|(f, _)| f == id).map(|(_, l)| l.clone()))
                    .or_else(|| t.attr("placeholder").map(str::to_owned))
                    .or_else(|| t.attr("aria-label").map(str::to_owned))
                    .unwrap_or_default();
                match kind.as_str() {
                    "submit" | "image" | "button" => form.buttons.push(Button {
                        label: if value.is_empty() {
                            "Submit".into()
                        } else {
                            value.clone()
                        },
                        name,
                        value,
                    }),
                    "hidden" => form.fields.push(Field {
                        name,
                        kind: FieldKind::Hidden,
                        value,
                        ..Default::default()
                    }),
                    "checkbox" | "radio" => {
                        let label = if label.is_empty() {
                            text_until(
                                html,
                                &all,
                                t.end,
                                &["input", "br", "label", "div", "p", "button", "form"],
                            )
                        } else {
                            label
                        };
                        form.fields.push(Field {
                            name,
                            kind: FieldKind::Checkbox,
                            value: if value.is_empty() { "on".into() } else { value },
                            label,
                            checked: t.attr("checked").is_some(),
                        })
                    }
                    "password" => form.fields.push(Field {
                        name,
                        kind: FieldKind::Password,
                        value,
                        label,
                        ..Default::default()
                    }),
                    "reset" | "file" => {}
                    _ => form.fields.push(Field {
                        name,
                        kind: FieldKind::Text,
                        value,
                        label,
                        ..Default::default()
                    }),
                }
            }
            ("button", false) => {
                let kind = t.attr("type").unwrap_or("submit").to_ascii_lowercase();
                if kind == "submit" {
                    let label = text_until(html, &all, t.end, &["button"]);
                    let form = current.get_or_insert_with(|| Form {
                        action: base.to_owned(),
                        ..Default::default()
                    });
                    form.buttons.push(Button {
                        name: t.attr("name").unwrap_or("").to_owned(),
                        value: t.attr("value").unwrap_or("").to_owned(),
                        label: if label.is_empty() {
                            "Submit".into()
                        } else {
                            label
                        },
                    });
                }
            }
            ("a", false) => {
                if let Some(href) = t.attr("href").filter(|h| {
                    !h.starts_with('#')
                        && !h.starts_with("javascript:")
                        && !h.starts_with("mailto:")
                }) {
                    let label = text_until(html, &all, t.end, &["a"]);
                    if !label.is_empty() {
                        links.push(Link {
                            href: resolve(base, href),
                            label,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(f) = current.take() {
        forms.push(f);
    }
    // A form with nothing to press is no way through; a page with no forms keeps its links.
    page.forms = forms
        .into_iter()
        .filter(|f| !f.buttons.is_empty())
        .collect();
    let way = |l: &Link| {
        let low = l.label.to_lowercase();
        WAYS_THROUGH.iter().any(|w| low.contains(w))
    };
    links.sort_by_key(|l| !way(l));
    links.truncate(8);
    page.links = links;
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gym_style_accept_page_reads_as_one_button_with_its_hidden_fields() {
        let html = r#"<html><head><title>Welcome to Iron Gym WiFi</title>
            <script>var x = "<form>";</script></head><body>
            <p>Please read our terms.</p>
            <form method="POST" action="/login">
              <input type="hidden" name="redirect" value="http://example.com/">
              <input type="checkbox" name="terms" id="t"> <label for="t">I agree to the terms</label>
              <button type="submit" name="accept" value="1">Accept &amp; Connect</button>
            </form><a href="/terms.html">Terms</a></body></html>"#;
        let page = parse(html, "http://10.0.0.1:8002/portal/index.php?zone=gym");
        assert_eq!(page.title, "Welcome to Iron Gym WiFi");
        assert_eq!(page.forms.len(), 1);
        let form = &page.forms[0];
        assert!(form.post);
        assert_eq!(form.action, "http://10.0.0.1:8002/login");
        assert_eq!(form.buttons[0].label, "Accept & Connect");
        assert_eq!(form.fields[0].kind, FieldKind::Hidden);
        assert_eq!(form.fields[1].label, "I agree to the terms");
        assert!(!form.fields[1].checked);
        assert_eq!(page.links[0].href, "http://10.0.0.1:8002/terms.html");
        assert!(!page.needs_browser());
    }

    #[test]
    fn a_script_only_page_needs_a_browser() {
        let page = parse(
            "<html><body><div id=app></div><script src=app.js></script></body></html>",
            "http://a/",
        );
        assert!(page.needs_browser());
    }

    #[test]
    fn addresses_resolve_against_the_page() {
        assert_eq!(resolve("http://h/a/b.html", "c.php"), "http://h/a/c.php");
        assert_eq!(
            resolve("http://h/a/b.html?x=1", "?y=2"),
            "http://h/a/b.html?y=2"
        );
        assert_eq!(resolve("https://h", "/go"), "https://h/go");
        assert_eq!(resolve("http://h/x", "//cdn/y"), "http://cdn/y");
        assert_eq!(resolve("http://h/x", ""), "http://h/x");
    }

    #[test]
    fn ways_through_come_first_among_links() {
        let html =
            r#"<a href="/privacy">Privacy</a><a href="/go?ok=1">Continue to the internet</a>"#;
        let page = parse(html, "http://p/");
        assert_eq!(page.links[0].label, "Continue to the internet");
    }

    #[test]
    fn form_values_are_encoded() {
        assert_eq!(encode("a b&c=d/é"), "a+b%26c%3Dd%2F%C3%A9");
    }
}
