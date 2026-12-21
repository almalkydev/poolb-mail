//! Contacts auto-miner (from sent/received headers), RFC 6350 vCard (`calcard`)
//! import/export, and 14-day upcoming birthday calculator.

use std::collections::HashMap;

use calcard::vcard::{VCard, VCardProperty, VCardValue};
use calcard::{Entry, Parser};
use chrono::{Datelike, NaiveDate};
use poolb_core::{
    Contact, ContactAddress, ContactSource, ContactStore, LabeledValue, Message, PoolbResult,
    new_id, now_ms,
};

use crate::rules::is_noreply_or_bounce;

/// Maximum recent messages scanned by the contacts auto-miner.
pub const MAX_MINED_MESSAGES: usize = 8_000;

/// Upcoming birthday entry returned by [`upcoming_birthdays`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpcomingBirthday {
    pub contact: Contact,
    pub days_until: u32,
    pub is_today: bool,
    pub turning_age: Option<u32>,
    pub next_date: NaiveDate,
}

/// Stateless Contacts engine handling mail-header mining, vCard import/export,
/// and 14-day upcoming birthday calculation.
#[derive(Debug, Default, Clone)]
pub struct ContactsEngine;

impl ContactsEngine {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Mines contacts from sent/received message headers (capped at [`MAX_MINED_MESSAGES`]),
    /// skipping automated `noreply`/bounce addresses, updating frequency & `last_contacted_at`,
    /// and preserving any existing user-edited or hidden contact records in `ContactStore`.
    pub async fn mine_from_messages(
        &self,
        messages: &[Message],
        own_addresses: &[String],
        store: &dyn ContactStore,
    ) -> PoolbResult<Vec<Contact>> {
        let own_set: std::collections::HashSet<String> = own_addresses
            .iter()
            .map(|a| a.trim().to_ascii_lowercase())
            .collect();

        let mut agg: HashMap<String, (Option<String>, u32, i64)> = HashMap::new();
        for msg in messages.iter().take(MAX_MINED_MESSAGES) {
            let participants = std::iter::once(&msg.from)
                .chain(&msg.to)
                .chain(&msg.cc)
                .chain(&msg.reply_to);

            for addr in participants {
                let email = addr.normalized_email();
                if email.is_empty()
                    || !email.contains('@')
                    || own_set.contains(&email)
                    || is_noreply_or_bounce(&email)
                {
                    continue;
                }
                let entry = agg.entry(email).or_insert((None, 0, msg.date));
                if entry.0.is_none()
                    && let Some(ref name) = addr.name
                    && !name.trim().is_empty()
                {
                    entry.0 = Some(name.trim().to_string());
                }
                entry.1 = entry.1.saturating_add(1);
                if msg.date > entry.2 {
                    entry.2 = msg.date;
                }
            }
        }

        let now = now_ms();
        let mut upserted = Vec::new();
        for (email, (name, freq, last_ts)) in agg {
            if let Some(mut existing) = store.find_by_email(&email).await? {
                if existing.is_hidden {
                    continue;
                }
                existing.frequency = existing.frequency.max(freq);
                existing.last_contacted_at = Some(
                    existing
                        .last_contacted_at
                        .map_or(last_ts, |prev| prev.max(last_ts)),
                );
                if existing.display_name.is_empty()
                    && let Some(n) = name
                {
                    existing.display_name = n;
                }
                existing.updated_at = now;
                store.upsert_contact(&existing).await?;
                upserted.push(existing);
            } else {
                let display_name = name.clone().unwrap_or_else(|| {
                    email
                        .split_once('@')
                        .map_or_else(|| email.clone(), |(l, _)| l.to_string())
                });
                let contact = Contact {
                    id: new_id(),
                    source: ContactSource::MailMined,
                    display_name,
                    given_name: None,
                    family_name: None,
                    nickname: None,
                    company: None,
                    job_title: None,
                    primary_email: Some(email.clone()),
                    emails: vec![LabeledValue {
                        label: "email".to_string(),
                        value: email,
                    }],
                    phones: Vec::new(),
                    addresses: Vec::new(),
                    urls: Vec::new(),
                    birthday: None,
                    notes: String::new(),
                    avatar_blob_hash: None,
                    is_vip: false,
                    is_starred: false,
                    is_hidden: false,
                    frequency: freq,
                    last_contacted_at: Some(last_ts),
                    created_at: now,
                    updated_at: now,
                };
                store.upsert_contact(&contact).await?;
                upserted.push(contact);
            }
        }

        Ok(upserted)
    }

    /// Parses one or more RFC 6350 / vCard 3.0/4.0 records from `.vcf` text using `calcard`.
    #[must_use]
    pub fn import_vcards(&self, vcf_text: &str) -> Vec<Contact> {
        let mut parser = Parser::new(vcf_text);
        let mut contacts = Vec::new();
        let now = now_ms();

        loop {
            match parser.entry() {
                Entry::VCard(vc) => {
                    contacts.push(vcard_to_contact(&vc, now));
                }
                Entry::Eof => break,
                _ => {}
            }
        }

        contacts
    }

    /// Exports contacts to a standards-compliant RFC 6350 vCard 4.0 `.vcf` string.
    #[must_use]
    pub fn export_vcards(&self, contacts: &[Contact]) -> String {
        let mut out = String::new();
        for c in contacts {
            out.push_str("BEGIN:VCARD\r\n");
            out.push_str("VERSION:4.0\r\n");
            out.push_str(&format!("UID:urn:uuid:{}\r\n", c.id));
            out.push_str(&format!("FN:{}\r\n", escape_vcard(&c.display_name)));
            out.push_str(&format!(
                "N:{};{};;;\r\n",
                escape_vcard(c.family_name.as_deref().unwrap_or("")),
                escape_vcard(c.given_name.as_deref().unwrap_or(""))
            ));
            if let Some(ref nick) = c.nickname
                && !nick.is_empty()
            {
                out.push_str(&format!("NICKNAME:{}\r\n", escape_vcard(nick)));
            }
            if let Some(ref org) = c.company
                && !org.is_empty()
            {
                out.push_str(&format!("ORG:{}\r\n", escape_vcard(org)));
            }
            if let Some(ref title) = c.job_title
                && !title.is_empty()
            {
                out.push_str(&format!("TITLE:{}\r\n", escape_vcard(title)));
            }
            for e in &c.emails {
                out.push_str(&format!(
                    "EMAIL;TYPE={}:{}\r\n",
                    e.label.to_ascii_uppercase(),
                    e.value.trim()
                ));
            }
            for p in &c.phones {
                out.push_str(&format!(
                    "TEL;TYPE={}:{}\r\n",
                    p.label.to_ascii_uppercase(),
                    p.value.trim()
                ));
            }
            for a in &c.addresses {
                out.push_str(&format!(
                    "ADR;TYPE={}:;;{};{};{};{};{}\r\n",
                    a.label.to_ascii_uppercase(),
                    escape_vcard(&a.street),
                    escape_vcard(&a.city),
                    escape_vcard(&a.region),
                    escape_vcard(&a.postal_code),
                    escape_vcard(&a.country)
                ));
            }
            for u in &c.urls {
                out.push_str(&format!("URL:{}\r\n", u.value.trim()));
            }
            if let Some(ref bday) = c.birthday
                && !bday.is_empty()
            {
                let basic = if let Some((year, m, d)) = parse_birthday_ymd(bday) {
                    match year {
                        Some(y) => format!("{y:04}{m:02}{d:02}"),
                        None => format!("--{m:02}{d:02}"),
                    }
                } else {
                    bday.trim().to_string()
                };
                out.push_str(&format!("BDAY:{basic}\r\n"));
            }
            if !c.notes.is_empty() {
                out.push_str(&format!("NOTE:{}\r\n", escape_vcard(&c.notes)));
            }
            out.push_str("END:VCARD\r\n");
        }
        out
    }

    /// Calculates all contacts whose birthday falls within `[today, today + window_days]`
    /// (default 14 days), handling `YYYY-MM-DD`, yearless `--MM-DD`, Feb 29 leap years,
    /// and Dec -> Jan year rollover, sorted by soonest first.
    #[must_use]
    pub fn upcoming_birthdays(
        &self,
        contacts: &[Contact],
        today: NaiveDate,
        window_days: u32,
    ) -> Vec<UpcomingBirthday> {
        let mut results = Vec::new();
        for c in contacts {
            if c.is_hidden {
                continue;
            }
            let Some(ref raw_bday) = c.birthday else {
                continue;
            };
            let Some((birth_year, month, day)) = parse_birthday_ymd(raw_bday) else {
                continue;
            };

            let candidate_this_year = resolve_birthday_in_year(today.year(), month, day);
            let next_date = if candidate_this_year >= today {
                candidate_this_year
            } else {
                resolve_birthday_in_year(today.year() + 1, month, day)
            };

            let diff = (next_date - today).num_days();
            if diff >= 0 && diff <= i64::from(window_days) {
                let turning_age = birth_year.and_then(|y| {
                    let age = next_date.year() - y;
                    (age >= 0).then_some(age as u32)
                });
                results.push(UpcomingBirthday {
                    contact: c.clone(),
                    days_until: diff as u32,
                    is_today: diff == 0,
                    turning_age,
                    next_date,
                });
            }
        }

        results.sort_by_key(|u| (u.days_until, u.contact.display_name.to_ascii_lowercase()));
        results
    }
}

fn vcard_to_contact(vc: &VCard, now: i64) -> Contact {
    let display_name = vc
        .property(&VCardProperty::Fn)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_text())
        .unwrap_or("")
        .to_string();

    let (family_name, given_name) = vc
        .property(&VCardProperty::N)
        .and_then(|e| e.values.first())
        .map(|v| match v {
            VCardValue::Component(parts) => (
                parts.first().cloned().filter(|s| !s.is_empty()),
                parts.get(1).cloned().filter(|s| !s.is_empty()),
            ),
            VCardValue::Text(t) => {
                let mut sp = t.split(';');
                (
                    sp.next().map(str::to_string).filter(|s| !s.is_empty()),
                    sp.next().map(str::to_string).filter(|s| !s.is_empty()),
                )
            }
            _ => (None, None),
        })
        .unwrap_or((None, None));

    let nickname = vc
        .property(&VCardProperty::Nickname)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_text())
        .map(str::to_string);
    let company = vc
        .property(&VCardProperty::Org)
        .and_then(|e| e.values.first())
        .and_then(|v| match v {
            VCardValue::Component(parts) => parts.first().cloned(),
            other => other.as_text().map(str::to_string),
        })
        .filter(|s| !s.is_empty());
    let job_title = vc
        .property(&VCardProperty::Title)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_text())
        .map(str::to_string);

    let mut emails = Vec::new();
    for e in vc.properties(&VCardProperty::Email) {
        if let Some(val) = e.values.first().and_then(|v| v.as_text()) {
            let label = e
                .params
                .iter()
                .find_map(|p| p.value.as_text().map(|s| s.to_ascii_lowercase()))
                .unwrap_or_else(|| "work".to_string());
            emails.push(LabeledValue {
                label,
                value: val.trim().to_string(),
            });
        }
    }

    let mut phones = Vec::new();
    for p in vc.properties(&VCardProperty::Tel) {
        if let Some(val) = p.values.first().and_then(|v| v.as_text()) {
            let label = p
                .params
                .iter()
                .find_map(|pm| pm.value.as_text().map(|s| s.to_ascii_lowercase()))
                .unwrap_or_else(|| "mobile".to_string());
            phones.push(LabeledValue {
                label,
                value: val.trim().to_string(),
            });
        }
    }

    let mut addresses = Vec::new();
    for a in vc.properties(&VCardProperty::Adr) {
        let label = a
            .params
            .iter()
            .find_map(|pm| pm.value.as_text().map(|s| s.to_ascii_lowercase()))
            .unwrap_or_else(|| "home".to_string());
        if let Some(VCardValue::Component(parts)) = a.values.first() {
            addresses.push(ContactAddress {
                label,
                street: parts.get(2).cloned().unwrap_or_default(),
                city: parts.get(3).cloned().unwrap_or_default(),
                region: parts.get(4).cloned().unwrap_or_default(),
                postal_code: parts.get(5).cloned().unwrap_or_default(),
                country: parts.get(6).cloned().unwrap_or_default(),
            });
        }
    }

    let mut urls = Vec::new();
    for u in vc.properties(&VCardProperty::Url) {
        if let Some(val) = u.values.first().and_then(|v| v.as_text()) {
            urls.push(LabeledValue {
                label: "web".to_string(),
                value: val.trim().to_string(),
            });
        }
    }

    let birthday = vc
        .property(&VCardProperty::Bday)
        .and_then(|e| e.values.first())
        .and_then(|v| match v {
            VCardValue::PartialDateTime(dt) => {
                let m = dt.month?;
                let d = dt.day?;
                match dt.year {
                    Some(y) => Some(format!("{y:04}-{m:02}-{d:02}")),
                    None => Some(format!("--{m:02}-{d:02}")),
                }
            }
            other => other.as_text().map(|s| s.trim().to_string()),
        });

    let notes = vc
        .property(&VCardProperty::Note)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_text())
        .unwrap_or("")
        .to_string();

    let primary_email = emails.first().map(|e| e.value.clone());
    let final_name = if !display_name.is_empty() {
        display_name
    } else {
        primary_email.clone().unwrap_or_else(|| "Unnamed".to_string())
    };

    Contact {
        id: new_id(),
        source: ContactSource::Imported,
        display_name: final_name,
        given_name,
        family_name,
        nickname,
        company,
        job_title,
        primary_email,
        emails,
        phones,
        addresses,
        urls,
        birthday,
        notes,
        avatar_blob_hash: None,
        is_vip: false,
        is_starred: false,
        is_hidden: false,
        frequency: 0,
        last_contacted_at: None,
        created_at: now,
        updated_at: now,
    }
}

/// Parses `YYYY-MM-DD`, `YYYYMMDD`, `--MM-DD`, or `--MMDD` into `(Option<year>, month, day)`.
#[must_use]
pub fn parse_birthday_ymd(raw: &str) -> Option<(Option<i32>, u32, u32)> {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix("--") {
        let digits: String = rest.chars().filter(char::is_ascii_digit).collect();
        if digits.len() == 4 {
            let m = digits[0..2].parse::<u32>().ok()?;
            let d = digits[2..4].parse::<u32>().ok()?;
            if (1..=12).contains(&m) && (1..=31).contains(&d) {
                return Some((None, m, d));
            }
        }
        return None;
    }

    if let Ok(date) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some((Some(date.year()), date.month(), date.day()));
    }
    if let Ok(date) = NaiveDate::parse_from_str(s, "%Y%m%d") {
        return Some((Some(date.year()), date.month(), date.day()));
    }
    None
}

fn resolve_birthday_in_year(year: i32, month: u32, day: u32) -> NaiveDate {
    if let Some(d) = NaiveDate::from_ymd_opt(year, month, day) {
        return d;
    }
    // Feb 29 on a non-leap year observes on Feb 28.
    NaiveDate::from_ymd_opt(year, 2, 28)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(year, 1, 1).expect("valid date"))
}

fn escape_vcard(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
}
