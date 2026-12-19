//! Wikipedia: searches and articles fetched over Wi-Fi on a worker, one small request each
//! (the radio directory's bounded curl fetch), and laid out there before the screens get them.
//! Nothing is kept on the player.
use crate::Runtime;
use reborn_core::wikipedia::{self, Hit, WikiRequest};
use reborn_ui::wikipedia::Prepared;
use std::cell::RefCell;
use std::sync::mpsc::{channel, Receiver, Sender};

enum Reply {
    Search(String, Result<Vec<Hit>, String>),
    Article(WikiRequest, Result<Prepared, String>),
}

thread_local! {
    static REPLIES: RefCell<(Sender<Reply>, Receiver<Reply>)> = RefCell::new(channel());
}

/// What `request` brings back, fetched and laid out (this blocks on the network).
fn work(request: WikiRequest) -> Reply {
    let fetch = reborn_platform::radio::fetch;
    match request {
        WikiRequest::Search(ref query) => {
            let answer = fetch(&wikipedia::search_url(query))
                .and_then(|bytes| wikipedia::parse_search(&bytes));
            Reply::Search(query.clone(), answer)
        }
        WikiRequest::Open(_) | WikiRequest::Random => {
            let url = match &request {
                WikiRequest::Open(title) => wikipedia::article_url(title),
                _ => wikipedia::random_url(),
            };
            let answer = fetch(&url)
                .and_then(|bytes| wikipedia::parse_article(&bytes))
                .map(Prepared::new);
            Reply::Article(request, answer)
        }
    }
}

impl Runtime {
    pub(crate) fn wikipedia(&mut self, request: WikiRequest) -> Result<(), String> {
        let send = REPLIES.with_borrow(|r| r.0.clone());
        std::thread::Builder::new()
            .name("wikipedia".into())
            .spawn(move || {
                let _ = send.send(work(request));
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Answers from Wikipedia; the screens drop answers to requests they no longer wait for.
    pub(crate) fn wikipedia_tick(&mut self) {
        let replies: Vec<Reply> = REPLIES.with_borrow(|r| r.1.try_iter().collect());
        if replies.is_empty() {
            return;
        }
        for reply in replies {
            match reply {
                Reply::Search(query, answer) => self.ui.wiki.searched(&query, answer),
                Reply::Article(request, answer) => self.ui.wiki.opened(&request, answer),
            }
        }
        self.dirty.mark_render();
    }
}
