//! LibriVox's network side: the API's and archive.org's JSON, and a book's MP3s saved to the
//! card, all through curl (TLS with certificate checks, redirects, timeouts), as the radio does.
//! Every call blocks; the player runs them in a worker. The API's and archive.org's answers
//! are read here into `reborn_core::librivox` records.
use reborn_core::librivox::{LvBook, LvSection, PAGE};
use serde_json::Value;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CURL: &str = "/usr/bin/curl";
const USER_AGENT: &str = concat!("Y2Reborn/", env!("CARGO_PKG_VERSION"), " (LibriVox)");
/// A list or a book's record is a few hundred kilobytes at most.
const JSON_MAX_BYTES: &str = "8000000";
/// A chapter is rarely past 100 MB even at 128 kbit/s.
const MP3_MAX_BYTES: &str = "400000000";

fn curl() -> String {
    std::env::var("REBORN_LIBRIVOX_CURL").unwrap_or_else(|_| CURL.into())
}

fn https_url(url: &str) -> bool {
    url.to_ascii_lowercase().starts_with("https://")
        && url.len() <= 2048
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn command() -> Command {
    let mut command = Command::new(curl());
    command
        .args(["--silent", "--show-error", "--location"])
        .args(["--max-redirs", "6", "--connect-timeout", "15"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--user-agent", USER_AGENT]);
    command
}

/// curl's exit status as a sentence a listener can read.
fn failure(code: Option<i32>) -> String {
    match code {
        Some(6) => "Couldn't reach the internet. Check Wi-Fi.".into(),
        Some(7) => "The server didn't answer. Check Wi-Fi.".into(),
        Some(28) => "The server took too long. Try again.".into(),
        Some(22) => "The server refused the request.".into(),
        Some(23) => "Couldn't write to the card. Is it full?".into(),
        Some(18) | Some(56) | Some(92) => "The connection dropped. Try again.".into(),
        Some(60) | Some(35) => "The server's certificate isn't trusted. Check the date.".into(),
        Some(63) => "A file was larger than expected.".into(),
        _ => "The request failed. Try again.".into(),
    }
}

/// A JSON answer (the LibriVox API, archive.org), bounded in size and time. A 404 counts as
/// an answer: the API says "no books" with one.
pub fn fetch_json(url: &str) -> Result<Vec<u8>, String> {
    if !https_url(url) {
        return Err("not an https address".into());
    }
    let output = command()
        .args(["--max-time", "45", "--max-filesize", JSON_MAX_BYTES])
        .args(["--write-out", "\n%{http_code}"])
        .arg("--")
        .arg(url)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("network tool unavailable: {e}"))?;
    let mut body = output.stdout;
    let status = body
        .iter()
        .rposition(|&b| b == b'\n')
        .map(|at| {
            let code = String::from_utf8_lossy(&body[at + 1..]).trim().to_owned();
            body.truncate(at);
            code
        })
        .unwrap_or_default();
    if !output.status.success() {
        return Err(failure(output.status.code()));
    }
    match status.as_str() {
        "404" => Ok(body),
        s if s.starts_with('2') => Ok(body),
        _ => Err(failure(Some(22))),
    }
}

/// Save `url` to `dest`: written to `dest.part` and renamed once whole, so a file that is there
/// is complete. `progress` hears the bytes so far about four times a second; `cancel` stops it
/// (the part is removed).
pub fn download(
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    if !https_url(url) {
        return Err("not an https address".into());
    }
    let part = dest.with_extension("part");
    let result = (|| {
        let mut child = command()
            .arg("--fail")
            .args(["--max-filesize", MP3_MAX_BYTES])
            // A stalled transfer (under 1 KB/s for a minute) gives up; a slow one goes on.
            .args(["--speed-limit", "1024", "--speed-time", "60"])
            .args(["--retry", "3", "--retry-delay", "2"])
            .arg("--output")
            .arg(&part)
            .arg("--")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("network tool unavailable: {e}"))?;
        let mut last = Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Stopped".to_owned());
            }
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(Some(status)) => return Err(failure(status.code())),
                Ok(None) => {}
                Err(e) => return Err(e.to_string()),
            }
            if last.elapsed() >= Duration::from_millis(250) {
                last = Instant::now();
                progress(std::fs::metadata(&part).map_or(0, |m| m.len()));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let size = std::fs::metadata(&part).map_or(0, |m| m.len());
        if size == 0 {
            return Err("The server sent an empty file.".to_owned());
        }
        progress(size);
        std::fs::rename(&part, dest).map_err(|e| write_error(&e))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// A file system error as a sentence.
pub fn write_error(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(libc::ENOSPC) => "The card is full.".into(),
        Some(libc::EROFS) => "The card is read-only.".into(),
        _ => format!("Couldn't save the file ({e})."),
    }
}

// ---------------------------------------------------------------- the answers

/// The API's address for audiobook records.
const FEED: &str = "https://librivox.org/api/feed/audiobooks/";
/// Fields a list needs (the full record of a long book runs to many kilobytes).
const LIST_FIELDS: &str = "{id,title,authors,totaltimesecs,num_sections,language,url_zip_file}";

/// `text` as a URL query value.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn list_url(filter: &str) -> String {
    format!(
        "{FEED}?format=json&limit={PAGE}&fields={}{filter}",
        encode(LIST_FIELDS)
    )
}

/// Books whose title starts with `words` (the API matches from the title's start; a leading
/// "The" or "A" typed or not is tried by the caller).
pub fn title_url(words: &str) -> String {
    list_url(&format!("&title={}", encode(&format!("^{}", words.trim()))))
}

/// Books by an author whose last name is the last word typed ("jane austen" asks Austen).
pub fn author_url(words: &str) -> String {
    let last = words.split_whitespace().last().unwrap_or("");
    list_url(&format!("&author={}", encode(last)))
}

/// The newest projects: the highest project numbers. More than a page is asked for, since
/// projects still being recorded have no files and are dropped.
pub fn new_url() -> String {
    format!(
        "{FEED}?format=json&limit={}&sort_field=id&sort_order=desc&fields={}",
        PAGE * 2,
        encode(LIST_FIELDS)
    )
}

/// One book with its chapters and readers.
pub fn book_url(id: &str) -> String {
    format!("{FEED}?format=json&extended=1&id={}", encode(id))
}

/// A book by its exact title, with its chapters (for one found on archive.org).
pub fn exact_title_url(title: &str) -> String {
    format!(
        "{FEED}?format=json&extended=1&limit=10&title={}",
        encode(title)
    )
}

/// The LibriVox collection on archive.org, most downloaded first.
pub fn popular_url() -> String {
    format!(
        "https://archive.org/advancedsearch.php?q={}&fl%5B%5D=identifier&fl%5B%5D=title\
         &fl%5B%5D=creator&sort%5B%5D=downloads+desc&rows={PAGE}&page=1&output=json",
        encode("collection:librivoxaudio AND mediatype:audio")
    )
}

/// An archive.org item's files and metadata.
pub fn archive_url(identifier: &str) -> String {
    format!("https://archive.org/metadata/{}", encode(identifier))
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Array(items) => items
            .iter()
            .map(text)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

/// A count or a length in seconds, sent as a number, "1234", "1234.56" or "20:34".
fn seconds(v: &Value) -> u64 {
    match v {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().map(|f| f.max(0.) as u64))
            .unwrap_or(0),
        Value::String(s) if s.contains(':') => s
            .trim()
            .split(':')
            .try_fold(0u64, |acc, part| {
                part.trim()
                    .split('.')
                    .next()
                    .and_then(|p| p.parse::<u64>().ok())
                    .map(|n| acc * 60 + n)
            })
            .unwrap_or(0),
        Value::String(s) => s.trim().parse::<f64>().map_or(0, |f| f.max(0.) as u64),
        _ => 0,
    }
}

/// An http address made https (archive.org serves both; the player never sends plain http).
pub fn secure(url: &str) -> String {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_owned(),
    }
}

/// The archive.org item in an address: `…/details/<id>`, `…/download/<id>/…`.
pub fn identifier_from(url: &str) -> Option<String> {
    let after = url
        .split_once("/details/")
        .or_else(|| url.split_once("/download/"))?
        .1;
    let id = after.split(['/', '?', '#']).next()?;
    (!id.is_empty()).then(|| id.to_owned())
}

fn authors(v: &Value) -> String {
    v.as_array()
        .map(|list| {
            list.iter()
                .map(|a| {
                    [text(&a["first_name"]), text(&a["last_name"])]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

/// "A", "A and B", "A and 12 others".
fn readers_line(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, rest @ ..] => format!("{a} and {} others", rest.len()),
    }
}

fn book_of(v: &Value) -> LvBook {
    let mut readers: Vec<String> = vec![];
    let sections = v["sections"]
        .as_array()
        .map(|list| {
            let mut sections: Vec<LvSection> = list
                .iter()
                .filter_map(|s| {
                    let url = secure(&text(&s["listen_url"]));
                    if url.is_empty() {
                        return None;
                    }
                    let names: Vec<String> = s["readers"]
                        .as_array()
                        .map(|r| {
                            r.iter()
                                .map(|r| text(&r["display_name"]))
                                .filter(|n| !n.is_empty())
                                .collect()
                        })
                        .unwrap_or_default();
                    for name in &names {
                        if !readers.contains(name) {
                            readers.push(name.clone());
                        }
                    }
                    Some(LvSection {
                        number: seconds(&s["section_number"]) as u32,
                        title: text(&s["title"]),
                        secs: seconds(&s["playtime"]),
                        url,
                        reader: readers_line(&names),
                    })
                })
                .collect();
            sections.sort_by_key(|s| s.number);
            sections
        })
        .unwrap_or_default();
    let archive = identifier_from(&text(&v["url_iarchive"]))
        .or_else(|| identifier_from(&text(&v["url_zip_file"])))
        .unwrap_or_default();
    LvBook {
        id: text(&v["id"]),
        archive,
        title: text(&v["title"]),
        author: authors(&v["authors"]),
        reader: readers_line(&readers),
        language: text(&v["language"]),
        total_secs: seconds(&v["totaltimesecs"]),
        chapters: seconds(&v["num_sections"]) as usize,
        sections,
    }
}

fn json(bytes: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(bytes).map_err(|_| "LibriVox sent something unreadable".to_owned())
}

/// Books from the audiobooks feed. "Audiobooks could not be found" is no books, not an error;
/// projects still being recorded (no length, no files) are left out.
pub fn parse_feed(bytes: &[u8]) -> Result<Vec<LvBook>, String> {
    let v = json(bytes)?;
    if v.get("error").is_some() {
        return Ok(vec![]);
    }
    Ok(v["books"]
        .as_array()
        .map(|books| {
            books
                .iter()
                .map(book_of)
                .filter(|b| !b.title.is_empty() && b.total_secs > 0)
                .collect()
        })
        .unwrap_or_default())
}

/// "Austen, Jane" as "Jane Austen"; other forms as they are.
fn natural_name(name: &str) -> String {
    match name.split_once(", ") {
        Some((last, first))
            if !first.contains(',') && !first.chars().any(|c| c.is_ascii_digit()) =>
        {
            format!("{first} {last}")
        }
        _ => name.to_owned(),
    }
}

/// archive.org's search answer: items of the LibriVox collection.
pub fn parse_popular(bytes: &[u8]) -> Result<Vec<LvBook>, String> {
    let v = json(bytes)?;
    let docs = v["response"]["docs"]
        .as_array()
        .ok_or("archive.org sent no list")?;
    Ok(docs
        .iter()
        .filter_map(|d| {
            let archive = text(&d["identifier"]);
            let title = text(&d["title"]);
            if archive.is_empty() || title.is_empty() {
                return None;
            }
            let author = match &d["creator"] {
                Value::Array(list) => list
                    .iter()
                    .map(|c| natural_name(&text(c)))
                    .collect::<Vec<_>>()
                    .join(", "),
                other => natural_name(&text(other)),
            };
            Some(LvBook {
                archive,
                title,
                author,
                ..Default::default()
            })
        })
        .collect())
}

/// MP3 formats archive.org lists for a LibriVox item, the one to download first.
const MP3_FORMATS: [&str; 4] = ["64Kbps MP3", "VBR MP3", "128Kbps MP3", "MP3"];

/// A book from archive.org's item metadata: its MP3s in track order, the 64 kbit/s ones
/// where there are.
pub fn parse_archive(bytes: &[u8], identifier: &str) -> Result<LvBook, String> {
    let v = json(bytes)?;
    let files = v["files"]
        .as_array()
        .filter(|f| !f.is_empty())
        .ok_or("archive.org has no files for this book")?;
    let format = MP3_FORMATS
        .iter()
        .find(|f| files.iter().any(|file| text(&file["format"]) == **f))
        .ok_or("This book has no MP3 files")?;
    let mut chosen: Vec<(u32, String, LvSection)> = files
        .iter()
        .filter(|f| text(&f["format"]) == *format)
        .filter_map(|f| {
            let name = text(&f["name"]);
            if name.is_empty() {
                return None;
            }
            let track = text(&f["track"])
                .split('/')
                .next()
                .and_then(|n| n.trim().parse::<u32>().ok())
                .unwrap_or(0);
            let title = text(&f["title"]);
            Some((
                track,
                name.clone(),
                LvSection {
                    number: track,
                    title: if title.is_empty() {
                        name.trim_end_matches(".mp3").to_owned()
                    } else {
                        title
                    },
                    secs: seconds(&f["length"]),
                    url: format!(
                        "https://archive.org/download/{}/{}",
                        encode(identifier),
                        name.split('/').map(encode).collect::<Vec<_>>().join("/")
                    ),
                    reader: String::new(),
                },
            ))
        })
        .collect();
    chosen.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let mut sections: Vec<LvSection> = chosen.into_iter().map(|(_, _, s)| s).collect();
    for (i, s) in sections.iter_mut().enumerate() {
        if s.number == 0 {
            s.number = i as u32 + 1;
        }
    }
    let meta = &v["metadata"];
    let total_secs = sections.iter().map(|s| s.secs).sum();
    Ok(LvBook {
        archive: identifier.to_owned(),
        title: text(&meta["title"]),
        author: match &meta["creator"] {
            Value::Array(list) => list
                .iter()
                .map(|c| natural_name(&text(c)))
                .collect::<Vec<_>>()
                .join(", "),
            other => natural_name(&text(other)),
        },
        language: text(&meta["language"]),
        total_secs,
        chapters: sections.len(),
        sections,
        ..Default::default()
    })
}

/// The LibriVox entry of an archive.org book among books of its title: the one whose files are
/// that item.
pub fn matching<'a>(books: &'a [LvBook], identifier: &str) -> Option<&'a LvBook> {
    books
        .iter()
        .find(|b| b.archive.eq_ignore_ascii_case(identifier) && !b.sections.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED_BOOK: &str = r#"{"books":[{"id":"52","title":"Pride and Prejudice",
        "language":"English","num_sections":"3","totaltime":"11:35:12","totaltimesecs":41712,
        "url_zip_file":"http://www.archive.org/download/pride_prejudice_0711_librivox/pride_prejudice_0711_librivox_64kb_mp3.zip",
        "url_iarchive":"http://archive.org/details/pride_prejudice_0711_librivox",
        "authors":[{"id":"68","first_name":"Jane","last_name":"Austen","dob":"1775","dod":"1817"}],
        "sections":[
          {"id":"2","section_number":"2","title":"Chapter 2","listen_url":"http://www.archive.org/download/pride_prejudice_0711_librivox/prideandprejudice_02_austen_64kb.mp3","playtime":"603","readers":[{"reader_id":"1","display_name":"Annie Coleman"}]},
          {"id":"1","section_number":"1","title":"Chapter 1","listen_url":"http://www.archive.org/download/pride_prejudice_0711_librivox/prideandprejudice_01_austen_64kb.mp3","playtime":"512","readers":[{"reader_id":"1","display_name":"Annie Coleman"}]},
          {"id":"3","section_number":"3","title":"Chapter 3: Netherfield","listen_url":"https://archive.org/download/pride_prejudice_0711_librivox/prideandprejudice_03_austen_64kb.mp3","playtime":700,"readers":[{"reader_id":"2","display_name":"Kara Shallenberg"}]}
        ]},
        {"id":"9999","title":"Not Yet Recorded","totaltimesecs":0,"authors":[]}]}"#;

    #[test]
    fn a_feed_book_has_its_chapters_in_order_with_readers_and_https_files() {
        let books = parse_feed(FEED_BOOK.as_bytes()).unwrap();
        assert_eq!(books.len(), 1, "a project with no recording is left out");
        let b = &books[0];
        assert_eq!(
            (b.id.as_str(), b.title.as_str()),
            ("52", "Pride and Prejudice")
        );
        assert_eq!(b.author, "Jane Austen");
        assert_eq!(b.archive, "pride_prejudice_0711_librivox");
        assert_eq!((b.total_secs, b.chapter_count()), (41_712, 3));
        assert_eq!(b.reader, "Annie Coleman and Kara Shallenberg");
        let numbers: Vec<_> = b.sections.iter().map(|s| s.number).collect();
        assert_eq!(numbers, [1, 2, 3]);
        assert_eq!(b.sections[0].secs, 512);
        assert_eq!(b.sections[2].secs, 700);
        assert!(b.sections.iter().all(|s| s.url.starts_with("https://")));
        assert_eq!(b.detail(), "Jane Austen · 11 h 36 min");
    }

    #[test]
    fn no_books_found_is_an_empty_list_and_garbage_is_an_error() {
        let none = parse_feed(br#"{"error":"Audiobooks could not be found"}"#).unwrap();
        assert!(none.is_empty());
        assert!(parse_feed(b"<html>").is_err());
    }

    #[test]
    fn search_addresses_match_how_the_api_searches() {
        let t = title_url(" pride and ");
        assert!(t.ends_with("&title=%5Epride%20and"), "{t}");
        assert!(t.starts_with("https://librivox.org/api/feed/audiobooks/?format=json"));
        let a = author_url("Jane Austen");
        assert!(a.ends_with("&author=Austen"), "{a}");
        assert!(new_url().contains("sort_order=desc"));
        assert!(book_url("52").ends_with("extended=1&id=52"));
        assert!(popular_url().contains("collection%3Alibrivoxaudio"));
        assert_eq!(
            archive_url("pride_prejudice_0711_librivox"),
            "https://archive.org/metadata/pride_prejudice_0711_librivox"
        );
    }

    #[test]
    fn popular_items_name_their_author_the_natural_way() {
        let body = br#"{"responseHeader":{},"response":{"numFound":2,"start":0,"docs":[
            {"identifier":"art_of_war_librivox","title":"The Art of War","creator":"Sun Tzu"},
            {"identifier":"pride_prejudice_0711_librivox","title":"Pride and Prejudice","creator":["Austen, Jane"]},
            {"identifier":"","title":"Broken"}]}}"#;
        let books = parse_popular(body).unwrap();
        assert_eq!(books.len(), 2);
        assert_eq!(books[0].author, "Sun Tzu");
        assert_eq!(books[1].author, "Jane Austen");
        assert_eq!(books[1].archive, "pride_prejudice_0711_librivox");
        assert!(books[1].id.is_empty());
    }

    #[test]
    fn an_archive_item_keeps_its_64k_mp3s_in_track_order() {
        let body = br#"{"metadata":{"title":"The Art of War","creator":"Sun Tzu","language":"eng"},
          "files":[
            {"name":"artofwar_02_suntzu_64kb.mp3","format":"64Kbps MP3","title":"Waging War","track":"02","length":"05:10"},
            {"name":"artofwar_01_suntzu.mp3","format":"128Kbps MP3","title":"Laying Plans","track":"01","length":"312.4"},
            {"name":"artofwar_01_suntzu_64kb.mp3","format":"64Kbps MP3","title":"Laying Plans","track":"01/13","length":"312.4"},
            {"name":"cover.jpg","format":"JPEG"}]}"#;
        let b = parse_archive(body, "art_of_war_librivox").unwrap();
        assert_eq!(
            (b.title.as_str(), b.author.as_str()),
            ("The Art of War", "Sun Tzu")
        );
        let titles: Vec<_> = b.sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Laying Plans", "Waging War"]);
        assert_eq!(b.sections[1].secs, 310);
        assert_eq!(b.total_secs, 622);
        assert_eq!(
            b.sections[0].url,
            "https://archive.org/download/art_of_war_librivox/artofwar_01_suntzu_64kb.mp3"
        );
        assert!(parse_archive(br#"{"files":[{"name":"a.jpg","format":"JPEG"}]}"#, "x").is_err());
        assert!(parse_archive(b"{}", "x").is_err());
    }

    #[test]
    fn the_entry_of_an_archive_item_is_found_by_its_files() {
        let books = parse_feed(FEED_BOOK.as_bytes()).unwrap();
        assert!(matching(&books, "pride_prejudice_0711_librivox").is_some());
        assert!(matching(&books, "pride_prejudice_v2_librivox").is_none());
    }

    #[test]
    fn archive_items_are_read_from_their_addresses() {
        assert_eq!(
            identifier_from("https://archive.org/details/abc_librivox?x"),
            Some("abc_librivox".into())
        );
        assert_eq!(identifier_from("https://example.com/"), None);
        assert_eq!(
            secure("http://www.archive.org/a"),
            "https://www.archive.org/a"
        );
    }
    use std::os::unix::fs::PermissionsExt;

    fn fake_curl(dir: &Path, script: &str) -> std::path::PathBuf {
        let path = dir.join("curl");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("reborn-librivox-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_https_addresses_are_fetched() {
        assert!(fetch_json("http://librivox.org/api").is_err());
        assert!(fetch_json("file:///etc/passwd").is_err());
        let cancel = AtomicBool::new(false);
        assert!(download("ftp://x/y.mp3", Path::new("/tmp/x.mp3"), &cancel, |_| {}).is_err());
    }

    #[test]
    fn curl_failures_read_as_sentences() {
        assert!(failure(Some(6)).contains("Wi-Fi"));
        assert!(failure(Some(23)).contains("full"));
        assert_eq!(failure(None), "The request failed. Try again.");
        let full = io::Error::from_raw_os_error(libc::ENOSPC);
        assert_eq!(write_error(&full), "The card is full.");
    }

    // One test sets REBORN_LIBRIVOX_CURL for the process; the others never reach curl.
    #[test]
    fn json_and_files_come_through_curl() {
        let dir = scratch("curl");
        // The fake writes "ok" to the file after --output, or a JSON body and a status.
        let script = r#"out=""
while [ $# -gt 0 ]; do
  case "$1" in
    --output) out="$2"; shift ;;
    --) shift; url="$1" ;;
  esac
  shift
done
case "$url" in
  *missing*) printf '{"error":"Audiobooks could not be found"}\n404'; exit 0 ;;
  *refused*) printf 'nope\n500'; exit 0 ;;
  *broken*) exit 6 ;;
  *slow*) sleep 5; exit 0 ;;
esac
if [ -n "$out" ]; then printf 'ID3-data' > "$out"; else printf '{"books":[]}\n200'; fi"#;
        std::env::set_var("REBORN_LIBRIVOX_CURL", fake_curl(&dir, script));
        assert_eq!(
            fetch_json("https://librivox.org/api/x").unwrap(),
            br#"{"books":[]}"#
        );
        assert_eq!(
            fetch_json("https://librivox.org/missing").unwrap(),
            br#"{"error":"Audiobooks could not be found"}"#
        );
        assert!(fetch_json("https://broken.example/")
            .unwrap_err()
            .contains("Wi-Fi"));
        assert!(fetch_json("https://refused.example/")
            .unwrap_err()
            .contains("refused"));
        let cancel = AtomicBool::new(false);
        let dest = dir.join("01 - Chapter 1.mp3");
        let mut heard = 0;
        download(
            "https://archive.org/download/a/b.mp3",
            &dest,
            &cancel,
            |n| heard = n,
        )
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"ID3-data");
        assert_eq!(heard, 8);
        assert!(!dest.with_extension("part").exists());
        let gone = dir.join("02.mp3");
        assert!(download("https://broken.example/2.mp3", &gone, &cancel, |_| {}).is_err());
        assert!(!gone.exists() && !gone.with_extension("part").exists());
        cancel.store(true, Ordering::Relaxed);
        let started = Instant::now();
        let stopped = download(
            "https://slow.example/3.mp3",
            &dir.join("03.mp3"),
            &cancel,
            |_| {},
        );
        assert_eq!(stopped.unwrap_err(), "Stopped");
        assert!(started.elapsed() < Duration::from_secs(3));
        std::env::remove_var("REBORN_LIBRIVOX_CURL");
        let _ = std::fs::remove_dir_all(dir);
    }
}
