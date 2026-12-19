//! Settings > Wi-Fi > Sign In: a Wi-Fi network's sign-in page (a hotel's, a gym's) as plain rows:
//! its boxes to type in, its tick boxes, its buttons and its likely links. The listener presses
//! every button; nothing is accepted on their behalf. The player fetches and sends the page
//! (`reborn_platform::portal`) when `request` is set, and fills this view with what came back.
use crate::pages::{row, Page};
use crate::{keyboard, RowKind, Ui};
use reborn_core::{AppModel, Effect, Screen};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PortalState {
    #[default]
    Checking,
    /// A button or link was pressed and its answer is awaited.
    Sending,
    Online,
    Page,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortalRequest {
    Check,
    Press { form: usize, button: usize },
    Follow(usize),
    Save,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PortalFieldKind {
    #[default]
    Text,
    Password,
    Checkbox,
}

/// A box or tick box the listener can change (hidden fields stay with the player).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PortalField {
    pub label: String,
    pub kind: PortalFieldKind,
    pub value: String,
    pub checked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PortalForm {
    pub fields: Vec<PortalField>,
    pub buttons: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PortalView {
    pub state: PortalState,
    pub title: String,
    pub forms: Vec<PortalForm>,
    pub links: Vec<String>,
    pub needs_browser: bool,
    /// Where the page was saved, after Save Page.
    pub saved: Option<String>,
    /// What the player should do next; it takes it.
    pub request: Option<PortalRequest>,
    /// The connected network was found to have a sign-in page.
    pub detected: bool,
}

impl PortalView {
    fn ask(&mut self, request: PortalRequest) {
        self.state = match request {
            PortalRequest::Check => PortalState::Checking,
            PortalRequest::Save => self.state.clone(),
            _ => PortalState::Sending,
        };
        self.request = Some(request);
    }

    pub(crate) fn typed(&mut self, form: usize, field: usize, text: String) {
        if let Some(f) = self
            .forms
            .get_mut(form)
            .and_then(|f| f.fields.get_mut(field))
        {
            f.value = text;
        }
    }
}

pub(crate) fn page(ui: &Ui) -> Page {
    let p = &ui.portal;
    let again = || row("Check Again", "portal_again", "");
    let save = || row("Save Page for Help", "portal_save", "");
    let mut page = match &p.state {
        PortalState::Checking => Page::hero("Checking This Wi-Fi…", "Looking for a sign-in page."),
        PortalState::Sending => Page::hero("Sending…", "Waiting for the Wi-Fi's answer."),
        PortalState::Online => Page::hero(
            "You're Online",
            "This Wi-Fi lets the Y2 onto the internet. No sign-in needed.",
        )
        .with_rows(vec![again()]),
        PortalState::Failed(why) => Page::hero("Couldn't Reach the Sign-In Page", why)
            .with_rows(vec![row("Try Again", "portal_again", "")]),
        PortalState::Page if p.needs_browser => Page::hero(
            "This Page Needs a Full Browser",
            "Save it, then send the file Wi-Fi/sign-in-page.html from the Y2's storage for a look.",
        )
        .with_rows(vec![save(), again()]),
        PortalState::Page => {
            let mut rows = vec![];
            for (f, form) in p.forms.iter().enumerate() {
                for (i, field) in form.fields.iter().enumerate() {
                    let label = if field.label.is_empty() {
                        "Text"
                    } else {
                        &field.label
                    };
                    rows.push(match field.kind {
                        PortalFieldKind::Checkbox => {
                            row(label, &format!("portal_tick:{f}:{i}"), "")
                                .with_kind(RowKind::Toggle(field.checked))
                        }
                        PortalFieldKind::Password if !field.value.is_empty() => row(
                            label,
                            &format!("portal_field:{f}:{i}"),
                            "•".repeat(field.value.chars().count().min(12)),
                        ),
                        _ if field.value.is_empty() => {
                            row(label, &format!("portal_field:{f}:{i}"), "Type…")
                        }
                        _ => row(label, &format!("portal_field:{f}:{i}"), field.value.clone()),
                    });
                }
                for (b, label) in form.buttons.iter().enumerate() {
                    rows.push(row(label, &format!("portal_button:{f}:{b}"), "Press"));
                }
            }
            for (i, label) in p.links.iter().enumerate() {
                rows.push(row(label, &format!("portal_link:{i}"), "").with_kind(RowKind::Chevron));
            }
            rows.extend([again(), save()]);
            Page::rows(rows)
        }
    };
    page.status = match (
        &p.saved,
        p.state == PortalState::Page && !p.title.is_empty(),
    ) {
        (Some(path), _) => Some(format!("Saved to {path}")),
        (None, true) => Some(p.title.clone()),
        _ => None,
    };
    page
}

impl Ui {
    /// Settings > Wi-Fi > Sign In: open the page and look for the sign-in page at once.
    pub(crate) fn portal_open(&mut self, m: &mut AppModel) -> Effect {
        self.portal.saved = None;
        self.portal.ask(PortalRequest::Check);
        Self::go(m, Screen::WifiPortal, "");
        Effect::None
    }

    pub(crate) fn portal_select(&mut self, key: &str) -> Effect {
        let pair = |prefix: &str| -> Option<(usize, usize)> {
            let (a, b) = key.strip_prefix(prefix)?.split_once(':')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        };
        if key == "portal_again" {
            self.portal.ask(PortalRequest::Check);
        } else if key == "portal_save" {
            self.portal.ask(PortalRequest::Save);
        } else if let Some((form, button)) = pair("portal_button:") {
            self.portal.ask(PortalRequest::Press { form, button });
        } else if let Some(i) = key
            .strip_prefix("portal_link:")
            .and_then(|i| i.parse().ok())
        {
            self.portal.ask(PortalRequest::Follow(i));
        } else if let Some((f, i)) = pair("portal_tick:") {
            if let Some(field) = self
                .portal
                .forms
                .get_mut(f)
                .and_then(|x| x.fields.get_mut(i))
            {
                field.checked = !field.checked;
            }
        } else if let Some((f, i)) = pair("portal_field:") {
            let Some(field) = self.portal.forms.get(f).and_then(|x| x.fields.get(i)) else {
                return Effect::None;
            };
            self.keyboard = Some(keyboard::Keyboard::new(
                keyboard::Purpose::PortalField(f, i),
                field.value.clone(),
            ));
        }
        Effect::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> PortalView {
        PortalView {
            state: PortalState::Page,
            title: "Iron Gym WiFi".into(),
            forms: vec![PortalForm {
                fields: vec![PortalField {
                    label: "I agree to the terms".into(),
                    kind: PortalFieldKind::Checkbox,
                    ..Default::default()
                }],
                buttons: vec!["Accept".into()],
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_page_shows_its_tick_box_and_button_and_waits_for_a_press() {
        let mut ui = Ui {
            portal: view(),
            ..Default::default()
        };
        let p = page(&ui);
        let keys: Vec<&str> = p.rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "portal_tick:0:0",
                "portal_button:0:0",
                "portal_again",
                "portal_save"
            ]
        );
        assert_eq!(p.status.as_deref(), Some("Iron Gym WiFi"));
        assert!(ui.portal.request.is_none(), "nothing is pressed on its own");
        ui.portal_select("portal_tick:0:0");
        assert!(ui.portal.forms[0].fields[0].checked);
        ui.portal_select("portal_button:0:0");
        assert_eq!(
            ui.portal.request,
            Some(PortalRequest::Press { form: 0, button: 0 })
        );
        assert_eq!(ui.portal.state, PortalState::Sending);
    }
}
