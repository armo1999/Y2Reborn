//! Wikipedia: articles read on the wheel, online only. The screens ask with a `WikiRequest`; the
//! player fetches over Wi-Fi from Wikipedia's own API (the MediaWiki Action API with its
//! TextExtracts plain-text output) and hands back plain records. Text only: no pictures, no
//! tables, no links, so an article is a few kilobytes and nothing is kept on the player.
use serde::Deserialize;

/// The English Wikipedia's API.
pub const API: &str = "https://en.wikipedia.org/w/api.php";
/// Results a search lists.
pub const SEARCH_LIMIT: usize = 20;

/// What the Wikipedia screens ask the player for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WikiRequest {
    /// Articles matching these words.
    Search(String),
    /// The article with this exact title (a redirect is followed).
    Open(String),
    /// Any article.
    Random,
}

/// One search result: an article's title and its one-line description.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    /// "American singer-songwriter"; empty when the article has none.
    pub description: String,
}

/// A part of an article's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// A section heading: level 2 for a section, 3 and more for its subsections.
    Heading { level: u8, text: String },
    /// One paragraph.
    Text(String),
}

/// An article as the reader shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Article {
    pub title: String,
    pub blocks: Vec<Block>,
}

impl Article {
    /// The section headings, with their index in `blocks`.
    pub fn sections(&self) -> impl Iterator<Item = (usize, u8, &str)> {
        self.blocks.iter().enumerate().filter_map(|(i, b)| match b {
            Block::Heading { level, text } => Some((i, *level, text.as_str())),
            Block::Text(_) => None,
        })
    }
}

/// `text` for a URL's query: unreserved characters as they are, every other byte as %XX.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A search for `query`: titles with their short descriptions, best match first.
pub fn search_url(query: &str) -> String {
    format!(
        "{API}?action=query&format=json&formatversion=2&generator=search&gsrnamespace=0\
         &gsrlimit={SEARCH_LIMIT}&prop=description&gsrsearch={}",
        encode(query)
    )
}

/// What every article request asks for: the whole text as plain text, headings as `== H ==`.
const EXTRACT: &str = "action=query&format=json&formatversion=2&redirects=1\
                       &prop=extracts&explaintext=1&exsectionformat=wiki";

/// The article titled `title`.
pub fn article_url(title: &str) -> String {
    format!("{API}?{EXTRACT}&titles={}", encode(title))
}

/// One article picked at random.
pub fn random_url() -> String {
    format!("{API}?{EXTRACT}&generator=random&grnnamespace=0&grnlimit=1")
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    query: Option<Query>,
}

#[derive(Deserialize)]
struct Query {
    #[serde(default)]
    pages: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    /// A search result's rank, from 1.
    #[serde(default)]
    index: u32,
    #[serde(default)]
    extract: Option<String>,
    #[serde(default)]
    missing: bool,
}

fn pages(bytes: &[u8]) -> Result<Vec<Page>, String> {
    let reply: Reply = serde_json::from_slice(bytes)
        .map_err(|_| "Wikipedia sent something unreadable.".to_owned())?;
    Ok(reply.query.map(|q| q.pages).unwrap_or_default())
}

/// A search reply's results in rank order (an empty list when nothing matched).
pub fn parse_search(bytes: &[u8]) -> Result<Vec<Hit>, String> {
    let mut pages = pages(bytes)?;
    pages.sort_by_key(|p| p.index);
    Ok(pages
        .into_iter()
        .filter(|p| !p.title.is_empty())
        .map(|p| Hit {
            title: p.title,
            description: p.description,
        })
        .collect())
}

/// An article reply's article.
pub fn parse_article(bytes: &[u8]) -> Result<Article, String> {
    let page = pages(bytes)?
        .into_iter()
        .next()
        .filter(|p| !p.missing)
        .ok_or_else(|| "Wikipedia has no article with this name.".to_owned())?;
    let blocks = blocks(page.extract.as_deref().unwrap_or_default());
    if blocks.is_empty() {
        return Err("This article has no text to read.".into());
    }
    Ok(Article {
        title: page.title,
        blocks,
    })
}

/// Sections that hold only lists of sources and links, which plain text leaves empty or bare.
const SKIPPED: [&str; 11] = [
    "See also",
    "References",
    "Notes",
    "External links",
    "Further reading",
    "Citations",
    "Sources",
    "Bibliography",
    "Footnotes",
    "Notes and references",
    "Works cited",
];

/// A heading line's level and text: `== History ==` is (2, "History").
fn heading(line: &str) -> Option<(u8, &str)> {
    let marks = line.bytes().take_while(|&b| b == b'=').count();
    if marks < 2 || !line.ends_with(&"=".repeat(marks)) || line.len() <= marks * 2 {
        return None;
    }
    let text = line[marks..line.len() - marks].trim();
    (!text.is_empty()).then(|| (u8::try_from(marks).unwrap_or(u8::MAX), text))
}

/// The plain-text extract as headings and paragraphs. Reference and link sections are left out
/// with their subsections, and so is every heading with no text under it.
pub fn blocks(extract: &str) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    // Inside a skipped section: its level.
    let mut skipping: Option<u8> = None;
    for line in extract.lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        if let Some((level, text)) = heading(line) {
            if skipping.is_some_and(|s| level > s) {
                continue;
            }
            skipping = SKIPPED
                .iter()
                .any(|s| s.eq_ignore_ascii_case(text))
                .then_some(level);
            // A heading followed by one of the same or a higher level has nothing under it.
            while let Some(Block::Heading { level: last, .. }) = out.last() {
                if *last < level {
                    break;
                }
                out.pop();
            }
            if skipping.is_none() {
                out.push(Block::Heading {
                    level,
                    text: text.to_owned(),
                });
            }
            continue;
        }
        if skipping.is_none() {
            out.push(Block::Text(line.to_owned()));
        }
    }
    while matches!(out.last(), Some(Block::Heading { .. })) {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(level: u8, text: &str) -> Block {
        Block::Heading {
            level,
            text: text.into(),
        }
    }
    fn t(text: &str) -> Block {
        Block::Text(text.into())
    }

    #[test]
    fn queries_are_percent_encoded() {
        assert_eq!(encode("Rock & roll"), "Rock%20%26%20roll");
        assert_eq!(encode("Zürich"), "Z%C3%BCrich");
        assert!(search_url("a b").ends_with("&gsrsearch=a%20b"));
        assert!(article_url("C++").ends_with("&titles=C%2B%2B"));
        assert!(random_url().contains("generator=random"));
    }

    #[test]
    fn search_results_come_in_rank_order() {
        let reply = br#"{"batchcomplete":true,"query":{"pages":[
            {"pageid":2,"ns":0,"title":"Click wheel","index":2,"description":"Input device"},
            {"pageid":1,"ns":0,"title":"IPod","index":1},
            {"pageid":3,"ns":0,"title":"","index":3}]}}"#;
        assert_eq!(
            parse_search(reply).unwrap(),
            [
                Hit {
                    title: "IPod".into(),
                    description: String::new()
                },
                Hit {
                    title: "Click wheel".into(),
                    description: "Input device".into()
                }
            ]
        );
        assert_eq!(parse_search(br#"{"batchcomplete":true}"#).unwrap(), []);
        assert!(parse_search(b"<html>").is_err());
    }

    #[test]
    fn an_article_is_headings_and_paragraphs_without_reference_sections() {
        let extract = "The iPod is a player.\nIt has a wheel.\n\n\n== History ==\n\n\
            === Early years ===\nFirst sold in 2001.\n\n=== Empty ===\n\n\n== Design ==\n\
            Round.\n\n\n== See also ==\nZune\n\n=== More ===\nWalkman\n\n\n== References ==\n";
        let reply = serde_json::json!({"query": {"pages": [
            {"title": "IPod", "extract": extract}
        ]}})
        .to_string();
        let article = parse_article(reply.as_bytes()).unwrap();
        assert_eq!(article.title, "IPod");
        assert_eq!(
            article.blocks,
            [
                t("The iPod is a player."),
                t("It has a wheel."),
                h(2, "History"),
                h(3, "Early years"),
                t("First sold in 2001."),
                h(2, "Design"),
                t("Round."),
            ]
        );
        let sections: Vec<_> = article.sections().map(|(i, _, s)| (i, s)).collect();
        assert_eq!(
            sections,
            [(2, "History"), (3, "Early years"), (5, "Design")]
        );
    }

    #[test]
    fn a_missing_or_empty_article_says_so() {
        let missing = br#"{"query":{"pages":[{"ns":0,"title":"Nope","missing":true}]}}"#;
        assert!(parse_article(missing).unwrap_err().contains("no article"));
        let empty = br#"{"query":{"pages":[{"title":"X","extract":"== A ==\n"}]}}"#;
        assert!(parse_article(empty).is_err());
    }

    #[test]
    fn heading_lines_need_matching_marks() {
        assert_eq!(heading("== A =="), Some((2, "A")));
        assert_eq!(heading("==== Deep ===="), Some((4, "Deep")));
        assert_eq!(heading("= Title ="), None);
        assert_eq!(heading("== Odd ==="), Some((2, "Odd =")));
        assert_eq!(heading("===="), None);
        assert_eq!(heading("2 == 2"), None);
    }
}
