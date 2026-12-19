//! LibriVox: free public-domain audiobooks read by volunteers, found through LibriVox's own API
//! (`librivox.org/api/feed/audiobooks`) and archive.org, where every book's MP3s are kept.
//!
//! This module holds what the screens and the player share: the records, the requests and
//! the names a book is saved under. The addresses asked for and the readers of the answers
//! are `reborn_platform::librivox`'s.
//!
//! The API searches a title from its start (`title=^Pride`) and an author by last name only
//! (`author=Austen`), and sorts by project number alone, so New Releases are the highest
//! numbers. It knows nothing of popularity: Popular asks archive.org for the LibriVox
//! collection's most downloaded items, and a book opened from there is read from archive.org's
//! own file list (its LibriVox entry is looked up by its exact title for the readers).

/// Books a list asks for at once.
pub const PAGE: usize = 40;

/// A LibriVox book as the screens show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LvBook {
    /// LibriVox's project number; empty for a book found on archive.org alone.
    pub id: String,
    /// The archive.org item that holds its MP3s; empty until known.
    pub archive: String,
    pub title: String,
    /// "Jane Austen", "Mark Twain, Charles Dudley Warner".
    pub author: String,
    /// Who reads it: one name, "A and B", "A and 12 others"; empty until the book is opened.
    pub reader: String,
    pub language: String,
    pub total_secs: u64,
    /// The chapter count the list gave (the opened book's `sections` are the real list).
    pub chapters: usize,
    pub sections: Vec<LvSection>,
}

/// A chapter: one MP3 file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LvSection {
    pub number: u32,
    pub title: String,
    pub secs: u64,
    /// The 64 kbit/s MP3 on archive.org (https).
    pub url: String,
    pub reader: String,
}

impl LvBook {
    /// What the download will take on the card: the 64 kbit/s MP3s, 8000 bytes a second.
    pub fn estimated_bytes(&self) -> u64 {
        let secs = if self.total_secs > 0 {
            self.total_secs
        } else {
            self.sections.iter().map(|s| s.secs).sum()
        };
        secs * 8_000 + secs * 160
    }
    /// The chapters the book has, from its sections once opened.
    pub fn chapter_count(&self) -> usize {
        if self.sections.is_empty() {
            self.chapters
        } else {
            self.sections.len()
        }
    }
    /// "Jane Austen · 11 h 35 min".
    pub fn detail(&self) -> String {
        [self.author.clone(), length_words(self.total_secs)]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// What the LibriVox screens ask the player for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibriVoxRequest {
    /// Books whose title starts with these words.
    SearchTitle(String),
    /// Books by an author of this last name.
    SearchAuthor(String),
    /// The collection's most downloaded books (archive.org).
    Popular,
    /// The newest LibriVox projects.
    New,
    /// Open the book at this index of the results.
    Open(usize),
    /// Download the opened book into Audiobooks.
    Download,
    /// Stop the download under way (finished chapters stay).
    CancelDownload,
    /// Play the opened book, once downloaded, in the audiobook player.
    Play,
}

/// A name safe as one folder or file name on a FAT card: no `/ \ : * ? " < > |`, no control
/// characters, no leading or trailing dots or spaces, at most `max` characters.
pub fn safe_name(name: &str, max: usize) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let squeezed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = squeezed.chars().take(max).collect();
    cut.trim_matches(|c: char| c == '.' || c == ' ').to_owned()
}

/// The book's folder below Audiobooks: "Pride and Prejudice - Jane Austen".
pub fn folder_name(book: &LvBook) -> String {
    let title = safe_name(&book.title, 80);
    let author = safe_name(&book.author, 40);
    let name = if author.is_empty() {
        title
    } else {
        format!("{title} - {author}")
    };
    if name.is_empty() {
        format!("LibriVox {}", safe_name(&book.archive, 60))
    } else {
        name
    }
}

/// A chapter's file: "01 - Chapter 1.mp3", numbered to the book's width so they sort.
pub fn file_name(index: usize, count: usize, section: &LvSection) -> String {
    let width = count.max(1).to_string().len().max(2);
    let title = safe_name(&section.title, 80);
    if title.is_empty() {
        format!("{:0width$}.mp3", index + 1)
    } else {
        format!("{:0width$} - {title}.mp3", index + 1)
    }
}

/// "11 h 35 min", "42 min"; empty when unknown.
pub fn length_words(secs: u64) -> String {
    if secs == 0 {
        return String::new();
    }
    let minutes = secs.div_ceil(60);
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_and_file_names_are_safe_on_a_card() {
        let book = LvBook {
            title: "What Is Man? And Other Essays".into(),
            author: "Mark Twain".into(),
            ..Default::default()
        };
        assert_eq!(
            folder_name(&book),
            "What Is Man And Other Essays - Mark Twain"
        );
        let s = LvSection {
            title: "Chapter 1: The <Beginning>.".into(),
            ..Default::default()
        };
        assert_eq!(file_name(0, 27, &s), "01 - Chapter 1 The Beginning.mp3");
        assert_eq!(file_name(4, 120, &s), "005 - Chapter 1 The Beginning.mp3");
        assert_eq!(file_name(2, 3, &LvSection::default()), "03.mp3");
        assert_eq!(safe_name("..hidden..", 20), "hidden");
        let nameless = LvBook {
            archive: "x_librivox".into(),
            ..Default::default()
        };
        assert_eq!(folder_name(&nameless), "LibriVox x_librivox");
    }

    #[test]
    fn lengths_and_sizes_read_plainly() {
        assert_eq!(length_words(41_712), "11 h 36 min");
        assert_eq!(length_words(3_600), "1 h");
        assert_eq!(length_words(61), "2 min");
        assert_eq!(length_words(0), "");
        let book = LvBook {
            total_secs: 3_600,
            ..Default::default()
        };
        assert_eq!(book.estimated_bytes(), 3_600 * 8_160);
    }
}
