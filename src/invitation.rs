use adw::prelude::*;
use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::URL_SAFE};
use gtk::{gio, glib, pango};
use serde::{Deserialize, Serialize};

use crate::{
    accounts::AccountStore,
    gmail::{Message, Payload},
    mail::MailClient,
};

const PARSER: &str = include_str!("../scripts/calendar_preview.py");

#[derive(Serialize)]
struct Source {
    data: String,
    content_type: String,
}

#[derive(Deserialize)]
struct Preview {
    events: Vec<Event>,
    unreadable: bool,
}

#[derive(Deserialize)]
struct Person {
    name: String,
    address: String,
}

impl Person {
    fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.address
        } else {
            &self.name
        }
    }

    fn full_address(&self) -> String {
        if self.name.is_empty() || self.address.is_empty() || self.name == self.address {
            self.display_name().to_owned()
        } else {
            format!("{} <{}>", self.name, self.address)
        }
    }
}

#[derive(Deserialize)]
struct Event {
    kind: String,
    title: String,
    when: String,
    location: String,
    organizer: Option<Person>,
    guests: Vec<Person>,
    recurrence: String,
    occurrence: bool,
    description: String,
}

async fn read_previews(parts: Vec<Payload>, email: Option<String>, id: String) -> Result<Preview> {
    let mut sources = Vec::new();
    let mut unavailable = false;
    for part in parts {
        let content_type = part
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("Content-Type"))
            .map(|h| h.value.clone())
            .unwrap_or(part.mime_type);
        let data = if let Some(data) = part.body.data {
            data
        } else if let Some(email) = email.clone() {
            // Older cache entries kept only an IMAP path for named attachments.
            let id = id.clone();
            let downloaded = gio::spawn_blocking(move || -> Result<_> {
                MailClient::for_account(AccountStore::open()?, &email)?.attachment(&id, &part.body)
            })
            .await;
            match downloaded {
                Ok(Ok(bytes)) => URL_SAFE.encode(bytes),
                _ => {
                    unavailable = true;
                    continue;
                }
            }
        } else {
            unavailable = true;
            continue;
        };
        sources.push(Source { data, content_type });
    }
    if sources.is_empty() {
        anyhow::bail!("Calendar attachment unavailable. Refresh this mailbox to download it.");
    }
    let process = gio::Subprocess::newv(
        &["python3".as_ref(), "-c".as_ref(), PARSER.as_ref()],
        gio::SubprocessFlags::STDIN_PIPE
            | gio::SubprocessFlags::STDOUT_PIPE
            | gio::SubprocessFlags::STDERR_SILENCE,
    )?;
    let (out, _) = process
        .communicate_utf8_future(Some(serde_json::to_string(&sources)?))
        .await?;
    anyhow::ensure!(
        process.is_successful(),
        "Calendar preview unavailable. Check that Python GObject and libical are installed."
    );
    let mut preview: Preview =
        serde_json::from_str(out.as_deref().context("Empty calendar preview")?)?;
    preview.unreadable |= unavailable;
    Ok(preview)
}

fn text(value: &str, style: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(value)
        .xalign(0.0)
        .selectable(true)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .build();
    if !style.is_empty() {
        label.add_css_class(style);
    }
    label
}

fn event_card(event: Event, subject: &str) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 5);
    card.add_css_class("postbird-invitation");
    card.append(&text(&event.kind, "accent"));
    let title = if event.title.is_empty() {
        subject
    } else {
        &event.title
    };
    if !title.is_empty() {
        card.append(&text(title, "title-3"));
    }
    if !event.when.is_empty() {
        card.append(&text(&event.when, "heading"));
    }
    if event.occurrence {
        card.append(&text("This occurrence of a recurring meeting", "dim-label"));
    }
    if !event.location.is_empty() {
        card.append(&text(&event.location, ""));
    }
    if let Some(person) = event.organizer {
        card.append(&text(&format!("Organizer: {}", person.full_address()), ""));
    }
    if !event.guests.is_empty() {
        let mut names = event
            .guests
            .iter()
            .take(3)
            .map(Person::display_name)
            .collect::<Vec<_>>()
            .join(", ");
        if event.guests.len() > 3 {
            names.push_str(&format!(" +{}", event.guests.len() - 3));
        }
        let summary = gtk::Label::builder()
            .label(format!("Guests ({}): {names}", event.guests.len()))
            .xalign(0.0)
            .single_line_mode(true)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let addresses = event
            .guests
            .iter()
            .map(Person::full_address)
            .collect::<Vec<_>>()
            .join("\n");
        card.append(
            &gtk::Expander::builder()
                .label_widget(&summary)
                .child(&text(&addresses, ""))
                .build(),
        );
    }
    if !event.description.trim().is_empty() || !event.recurrence.is_empty() {
        let mut notes = event.description;
        if !event.recurrence.is_empty() {
            if !notes.is_empty() {
                notes.push_str("\n\n");
            }
            notes.push_str(&format!("Recurrence rule: {}", event.recurrence));
        }
        card.append(
            &gtk::Expander::builder()
                .label("Event details")
                .child(&text(&notes, ""))
                .build(),
        );
    }
    card
}

pub fn append_previews(body: &gtk::Box, message: &Message, email: Option<&str>) -> bool {
    let parts: Vec<_> = message
        .attachments()
        .into_iter()
        .filter(|p| p.is_calendar())
        .cloned()
        .collect();
    if parts.is_empty() {
        return false;
    }
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let status = text("Reading calendar attachment…", "dim-label");
    panel.append(&status);
    body.append(&panel);
    let panel = panel.downgrade();
    let id = message.id.clone();
    let subject = message.header("Subject").to_owned();
    let email = email.map(str::to_owned);
    glib::MainContext::default().spawn_local(async move {
        let result = read_previews(parts, email, id).await;
        let Some(panel) = panel.upgrade() else { return };
        match result {
            Ok(preview) => {
                panel.remove(&status);
                for event in preview.events {
                    panel.append(&event_card(event, &subject));
                }
                if preview.unreadable {
                    panel.append(&text(
                        "Meeting details unavailable for this calendar attachment.",
                        "dim-label",
                    ));
                }
            }
            Err(error) => status.set_text(&error.to_string()),
        }
    });
    true
}
