//! Settings > Wi-Fi > Sign In on the player: the page's requests (`ui.portal.request`) run in a
//! worker, since a sign-in page can take seconds to answer, and the page that comes back fills
//! the view. Only the listener's own press sends a form; nothing is accepted for them.
use crate::*;
use reborn_platform::portal::{self, FieldKind, Page, Probe};
use reborn_ui::portal::{
    PortalField, PortalFieldKind, PortalForm, PortalRequest, PortalState, PortalView,
};
use reborn_ui::WifiStatus;
use std::cell::RefCell;
use std::sync::mpsc::{channel, Receiver};

type Job = Box<dyn FnOnce() -> Outcome + Send>;

enum Outcome {
    Online,
    Page(Page),
    Failed(String),
}

#[derive(Default)]
struct Portal {
    /// The page as read, hidden fields and all; the view shows only what can be changed.
    page: Option<Page>,
    /// For each form, the page's index of each field in the view.
    shown: Vec<Vec<usize>>,
    worker: Option<Receiver<Outcome>>,
    /// The Wi-Fi state last seen, to notice a network that stops at a sign-in page.
    no_internet: bool,
}

thread_local! {
    static PORTAL: RefCell<Portal> = RefCell::new(Portal::default());
}

/// Probe; on a sign-in page, open it.
fn check() -> Outcome {
    match portal::probe() {
        Probe::Online => Outcome::Online,
        Probe::Portal(url) => match portal::fetch(&url) {
            Ok(page) => Outcome::Page(page),
            Err(e) => Outcome::Failed(e),
        },
        Probe::Offline(e) => Outcome::Failed(format!("No answer from the internet ({e}).")),
    }
}

/// After a press: the internet may be open now, else show the page that came back.
fn after(sent: Result<Page, String>) -> Outcome {
    match sent {
        Err(e) => Outcome::Failed(e),
        Ok(page) => match portal::probe() {
            Probe::Online => Outcome::Online,
            _ => Outcome::Page(page),
        },
    }
}

fn view_of(page: &Page) -> (Vec<PortalForm>, Vec<Vec<usize>>) {
    let mut forms = vec![];
    let mut shown = vec![];
    for form in &page.forms {
        let mut fields = vec![];
        let mut index = vec![];
        for (i, f) in form.fields.iter().enumerate() {
            let kind = match f.kind {
                FieldKind::Hidden => continue,
                FieldKind::Text => PortalFieldKind::Text,
                FieldKind::Password => PortalFieldKind::Password,
                FieldKind::Checkbox => PortalFieldKind::Checkbox,
            };
            index.push(i);
            fields.push(PortalField {
                label: f.label.clone(),
                kind,
                value: f.value.clone(),
                checked: f.checked,
            });
        }
        forms.push(PortalForm {
            fields,
            buttons: form.buttons.iter().map(|b| b.label.clone()).collect(),
        });
        shown.push(index);
    }
    (forms, shown)
}

impl Runtime {
    pub(crate) fn portal_tick(&mut self) {
        self.portal_watch_wifi();
        if let Some(request) = self.ui.portal.request.take() {
            self.portal_start(request);
            self.dirty.mark_render();
        }
        let outcome = PORTAL.with_borrow(|p| p.worker.as_ref().and_then(|w| w.try_recv().ok()));
        if let Some(outcome) = outcome {
            PORTAL.with_borrow_mut(|p| p.worker = None);
            self.portal_show(outcome);
            self.dirty.mark_render();
        }
    }

    /// A network that connects but reaches no internet often wants a sign-in: say where to go.
    fn portal_watch_wifi(&mut self) {
        let now = matches!(self.ui.wifi.status, WifiStatus::NoInternet(_));
        let was = PORTAL.with_borrow_mut(|p| std::mem::replace(&mut p.no_internet, now));
        if now && !was {
            self.ui.portal.detected = true;
            self.ui
                .flash("This Wi-Fi may need a sign-in: Settings › Wi-Fi › Sign In");
            self.dirty.mark_render();
        } else if !now && was {
            self.ui.portal.detected = false;
        }
    }

    fn portal_start(&mut self, request: PortalRequest) {
        if request == PortalRequest::Save {
            let page = PORTAL.with_borrow(|p| p.page.clone());
            match page.map(|page| portal::save(&page, &self.storage_roots())) {
                Some(Ok(path)) => self.ui.portal.saved = Some(path.display().to_string()),
                Some(Err(e)) => self.ui.flash(format!("Couldn't save the page: {e}")),
                None => self.ui.flash("No page to save yet"),
            }
            return;
        }
        // Copy what the listener typed and ticked into the page before it is sent.
        let view = self.ui.portal.forms.clone();
        let job: Option<Job> = PORTAL.with_borrow_mut(|p| {
            if let Some(page) = p.page.as_mut() {
                for (f, form) in view.iter().enumerate() {
                    for (i, field) in form.fields.iter().enumerate() {
                        let at = p.shown.get(f).and_then(|s| s.get(i)).copied();
                        if let Some(target) =
                            at.and_then(|at| page.forms.get_mut(f)?.fields.get_mut(at))
                        {
                            target.value = field.value.clone();
                            target.checked = field.checked;
                        }
                    }
                }
            }
            match request {
                PortalRequest::Check | PortalRequest::Save => Some(Box::new(check) as Job),
                PortalRequest::Press { form, button } => {
                    let form = p.page.as_ref()?.forms.get(form)?.clone();
                    let button = form.buttons.get(button).cloned();
                    Some(Box::new(move || after(portal::submit(&form, button.as_ref()))) as Job)
                }
                PortalRequest::Follow(i) => {
                    let link = p.page.as_ref()?.links.get(i)?.clone();
                    Some(Box::new(move || after(portal::follow(&link))) as Job)
                }
            }
        });
        let Some(job) = job else {
            self.ui.portal.state = PortalState::Failed("That part of the page is gone.".into());
            return;
        };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
        PORTAL.with_borrow_mut(|p| p.worker = Some(rx));
    }

    fn portal_show(&mut self, outcome: Outcome) {
        let v: &mut PortalView = &mut self.ui.portal;
        match outcome {
            Outcome::Online => {
                let was_page = v.state == PortalState::Sending;
                v.state = PortalState::Online;
                v.detected = false;
                PORTAL.with_borrow_mut(|p| p.page = None);
                if was_page {
                    self.ui.flash("You're online");
                }
            }
            Outcome::Failed(why) => v.state = PortalState::Failed(why),
            Outcome::Page(page) => {
                let (forms, shown) = view_of(&page);
                v.state = PortalState::Page;
                v.title = page.title.clone();
                v.forms = forms;
                v.links = page.links.iter().map(|l| l.label.clone()).collect();
                v.needs_browser = page.needs_browser();
                v.saved = None;
                PORTAL.with_borrow_mut(|p| {
                    p.page = Some(page);
                    p.shown = shown;
                });
            }
        }
    }
}
