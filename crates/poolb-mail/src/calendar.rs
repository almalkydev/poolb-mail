//! RFC 5545 iCalendar (`calcard`) parser/builder for inline `.ics` invites & iTIP RSVPs,
//! recurrence rule (`RRULE`) expansion, and unified `CalendarSyncClient` supporting
//! Local (`CalendarStore`), Google Calendar API v3, and Microsoft Graph Calendar.

use std::sync::Arc;
use std::time::Duration;

use calcard::common::PartialDateTime;
use calcard::icalendar::{
    ICalendar, ICalendarComponentType, ICalendarParameterName, ICalendarProperty, ICalendarValue,
};
use chrono::{DateTime, Datelike, Duration as ChronoDuration, NaiveDate, NaiveDateTime, Utc};
use poolb_core::{
    AccountId, Attendee, Calendar, CalendarEvent, CalendarEventLook, CalendarId, CalendarInvite,
    CalendarSource, CalendarStore, EmailAddress, EventId, PoolbError, PoolbResult,
    RecurrenceFrequency, RecurrenceRule, RsvpStatus, TimestampMs, new_id, now_ms,
};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::graph::GraphMailClient;
use crate::tls::{SsrfPolicy, build_ssrf_pinned_client};

/// Google Calendar API v3 base URL.
pub const GOOGLE_CALENDAR_V3_BASE: &str = "https://www.googleapis.com/calendar/v3";

/// Parses an RFC 5545 `.ics` string via `calcard` into a [`CalendarInvite`] for inline
/// email RSVP cards.
pub fn parse_ics_invite(ics_text: &str) -> PoolbResult<CalendarInvite> {
    let ical = ICalendar::parse(ics_text)
        .map_err(|_| PoolbError::Protocol("failed to parse iCalendar (.ics) payload".to_string()))?;

    let method = ical
        .components
        .iter()
        .find(|c| c.component_type == ICalendarComponentType::VCalendar)
        .and_then(|c| c.property(&ICalendarProperty::Method))
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_text())
        .unwrap_or("REQUEST")
        .to_ascii_uppercase();

    let vevent = ical
        .components
        .iter()
        .find(|c| c.component_type == ICalendarComponentType::VEvent)
        .ok_or_else(|| PoolbError::Protocol("iCalendar payload contains no VEVENT".to_string()))?;

    let ical_uid = vevent
        .uid()
        .map(str::to_string)
        .unwrap_or_else(new_id);
    let title = vevent
        .property(&ICalendarProperty::Summary)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_text())
        .unwrap_or("(No title)")
        .to_string();

    let (start_at, all_day) = vevent
        .property(&ICalendarProperty::Dtstart)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_partial_date_time())
        .map(partial_dt_to_ms)
        .unwrap_or_else(|| (now_ms(), false));

    let end_at = vevent
        .property(&ICalendarProperty::Dtend)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_partial_date_time())
        .map(|p| partial_dt_to_ms(p).0)
        .unwrap_or_else(|| {
            if all_day {
                start_at + 86_400_000
            } else {
                start_at + 3_600_000
            }
        });

    let location = vevent
        .property(&ICalendarProperty::Location)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_text())
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty());

    let meeting_url = vevent
        .property(&ICalendarProperty::Url)
        .and_then(|e| e.values.first())
        .and_then(|v| v.as_text())
        .map(str::to_string)
        .or_else(|| {
            location
                .as_deref()
                .filter(|l| l.starts_with("https://") || l.starts_with("http://"))
                .map(str::to_string)
        });

    let organizer = vevent.property(&ICalendarProperty::Organizer).and_then(|e| {
        let email = e.calendar_address()?.to_string();
        let name = e
            .parameter(&ICalendarParameterName::Cn)
            .and_then(|p| p.as_text())
            .map(str::to_string);
        Some(EmailAddress::new(email, name))
    });

    let mut attendees = Vec::new();
    for att in vevent.properties(&ICalendarProperty::Attendee) {
        let Some(email) = att.calendar_address() else {
            continue;
        };
        let name = att
            .parameter(&ICalendarParameterName::Cn)
            .and_then(|p| p.as_text())
            .map(str::to_string);
        let status = att
            .parameter(&ICalendarParameterName::Partstat)
            .and_then(|p| p.as_text())
            .map(parse_partstat)
            .unwrap_or(RsvpStatus::NeedsAction);
        let is_optional = att
            .parameter(&ICalendarParameterName::Role)
            .and_then(|p| p.as_text())
            .is_some_and(|r| r.eq_ignore_ascii_case("OPT-PARTICIPANT"));

        attendees.push(Attendee {
            email: email.to_string(),
            name,
            status,
            is_organizer: false,
            is_optional,
            is_self: false,
        });
    }

    let recurrence_summary = vevent
        .property(&ICalendarProperty::Rrule)
        .and_then(|e| e.values.first())
        .map(|v| match v {
            ICalendarValue::RecurrenceRule(rr) => format!("{:?}", rr.freq),
            other => other.as_text().unwrap_or("Recurring").to_string(),
        });

    Ok(CalendarInvite {
        ical_uid,
        method,
        title,
        start_at,
        end_at,
        all_day,
        location,
        meeting_url,
        organizer,
        attendees,
        my_rsvp: RsvpStatus::NeedsAction,
        recurrence_summary,
    })
}

/// Parses all `VEVENT`s from an RFC 5545 `.ics` file into `Vec<CalendarEvent>`.
pub fn parse_ics_events(
    ics_text: &str,
    calendar_id: &CalendarId,
    account_id: Option<AccountId>,
) -> PoolbResult<Vec<CalendarEvent>> {
    let ical = ICalendar::parse(ics_text)
        .map_err(|_| PoolbError::Protocol("failed to parse iCalendar (.ics) file".to_string()))?;
    let now = now_ms();
    let mut events = Vec::new();

    for vevent in ical
        .components
        .iter()
        .filter(|c| c.component_type == ICalendarComponentType::VEvent)
    {
        let ical_uid = vevent.uid().map(str::to_string);
        let title = vevent
            .property(&ICalendarProperty::Summary)
            .and_then(|e| e.values.first())
            .and_then(|v| v.as_text())
            .unwrap_or("(No title)")
            .to_string();
        let description = vevent
            .property(&ICalendarProperty::Description)
            .and_then(|e| e.values.first())
            .and_then(|v| v.as_text())
            .map(str::to_string);
        let location = vevent
            .property(&ICalendarProperty::Location)
            .and_then(|e| e.values.first())
            .and_then(|v| v.as_text())
            .map(str::to_string);

        let (start_at, all_day) = vevent
            .property(&ICalendarProperty::Dtstart)
            .and_then(|e| e.values.first())
            .and_then(|v| v.as_partial_date_time())
            .map(partial_dt_to_ms)
            .unwrap_or((now, false));
        let end_at = vevent
            .property(&ICalendarProperty::Dtend)
            .and_then(|e| e.values.first())
            .and_then(|v| v.as_partial_date_time())
            .map(|p| partial_dt_to_ms(p).0)
            .unwrap_or(start_at + 3_600_000);

        let organizer = vevent.property(&ICalendarProperty::Organizer).and_then(|e| {
            let email = e.calendar_address()?.to_string();
            let name = e
                .parameter(&ICalendarParameterName::Cn)
                .and_then(|p| p.as_text())
                .map(str::to_string);
            Some(EmailAddress::new(email, name))
        });

        let mut attendees = Vec::new();
        for att in vevent.properties(&ICalendarProperty::Attendee) {
            if let Some(email) = att.calendar_address() {
                let name = att
                    .parameter(&ICalendarParameterName::Cn)
                    .and_then(|p| p.as_text())
                    .map(str::to_string);
                let status = att
                    .parameter(&ICalendarParameterName::Partstat)
                    .and_then(|p| p.as_text())
                    .map(parse_partstat)
                    .unwrap_or(RsvpStatus::NeedsAction);
                attendees.push(Attendee {
                    email: email.to_string(),
                    name,
                    status,
                    is_organizer: false,
                    is_optional: false,
                    is_self: false,
                });
            }
        }

        let recurrence = vevent
            .property(&ICalendarProperty::Rrule)
            .and_then(|e| e.values.first())
            .and_then(|v| match v {
                ICalendarValue::RecurrenceRule(rr) => {
                    let freq = match rr.freq {
                        calcard::icalendar::ICalendarFrequency::Daily => RecurrenceFrequency::Daily,
                        calcard::icalendar::ICalendarFrequency::Weekly => {
                            RecurrenceFrequency::Weekly
                        }
                        calcard::icalendar::ICalendarFrequency::Monthly => {
                            RecurrenceFrequency::Monthly
                        }
                        calcard::icalendar::ICalendarFrequency::Yearly => {
                            RecurrenceFrequency::Yearly
                        }
                        _ => RecurrenceFrequency::Weekly,
                    };
                    Some(RecurrenceRule {
                        raw_rrule: format!("FREQ={:?}", rr.freq).to_ascii_uppercase(),
                        frequency: freq,
                        interval: u32::from(rr.interval.unwrap_or(1)),
                        count: rr.count,
                        until: rr.until.as_ref().map(|p| partial_dt_to_ms(p).0),
                        by_day: rr
                            .byday
                            .iter()
                            .map(|d| format!("{:?}", d.weekday).to_ascii_uppercase())
                            .collect(),
                        by_month_day: rr.bymonthday.clone(),
                    })
                }
                _ => None,
            });

        events.push(CalendarEvent {
            id: new_id(),
            calendar_id: calendar_id.clone(),
            account_id: account_id.clone(),
            source: CalendarSource::Ics,
            remote_id: ical_uid.clone(),
            remote_etag: None,
            ical_uid,
            title,
            description,
            location,
            meeting_url: None,
            start_at,
            end_at,
            all_day,
            time_zone: Some("UTC".to_string()),
            recurrence,
            recurrence_master_id: None,
            attendees,
            organizer,
            my_rsvp: Some(RsvpStatus::NeedsAction),
            look: CalendarEventLook::Standard,
            is_cancelled: false,
            reminder_minutes: Some(15),
            linked_message_id: None,
            color_override: None,
            can_edit: true,
            created_at: now,
            updated_at: now,
        });
    }

    Ok(events)
}

/// Builds a standards-compliant RFC 5545 / RFC 5546 iTIP `METHOD:REPLY` `.ics` payload
/// for responding to an email calendar invitation (`Accept`, `Tentative`, `Decline`).
#[must_use]
pub fn build_ics_rsvp(
    invite: &CalendarInvite,
    responder: &EmailAddress,
    status: RsvpStatus,
) -> String {
    let partstat = match status {
        RsvpStatus::Accepted => "ACCEPTED",
        RsvpStatus::Tentative => "TENTATIVE",
        RsvpStatus::Declined => "DECLINED",
        RsvpStatus::NeedsAction => "NEEDS-ACTION",
    };
    let dtstamp = format_ics_utc(now_ms());
    let dtstart = format_ics_utc(invite.start_at);
    let dtend = format_ics_utc(invite.end_at);
    let cn = responder
        .name
        .as_deref()
        .unwrap_or(&responder.email)
        .replace(['"', ';', '\r', '\n'], "");

    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "PRODID:-//Poolb Mail//Calendar//EN".to_string(),
        "VERSION:2.0".to_string(),
        "METHOD:REPLY".to_string(),
        "BEGIN:VEVENT".to_string(),
        format!("UID:{}", invite.ical_uid),
        format!("DTSTAMP:{dtstamp}"),
        format!("DTSTART:{dtstart}"),
        format!("DTEND:{dtend}"),
        format!("SUMMARY:{}", escape_ics_text(&invite.title)),
    ];

    if let Some(ref org) = invite.organizer {
        lines.push(format!("ORGANIZER:mailto:{}", org.email));
    }
    lines.push(format!(
        "ATTENDEE;CN=\"{cn}\";PARTSTAT={partstat}:mailto:{}",
        responder.email
    ));
    lines.push("END:VEVENT".to_string());
    lines.push("END:VCALENDAR".to_string());
    lines.join("\r\n") + "\r\n"
}

/// Serializes a [`CalendarEvent`] to an RFC 5545 `METHOD:REQUEST` / `PUBLISH` `.ics` document.
#[must_use]
pub fn build_ics_event(event: &CalendarEvent, method: &str) -> String {
    let uid = event.ical_uid.as_deref().unwrap_or(&event.id);
    let dtstamp = format_ics_utc(now_ms());
    let dtstart = format_ics_utc(event.start_at);
    let dtend = format_ics_utc(event.end_at);

    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "PRODID:-//Poolb Mail//Calendar//EN".to_string(),
        "VERSION:2.0".to_string(),
        format!("METHOD:{}", method.to_ascii_uppercase()),
        "BEGIN:VEVENT".to_string(),
        format!("UID:{uid}"),
        format!("DTSTAMP:{dtstamp}"),
        format!("DTSTART:{dtstart}"),
        format!("DTEND:{dtend}"),
        format!("SUMMARY:{}", escape_ics_text(&event.title)),
    ];

    if let Some(ref desc) = event.description {
        lines.push(format!("DESCRIPTION:{}", escape_ics_text(desc)));
    }
    if let Some(ref loc) = event.location {
        lines.push(format!("LOCATION:{}", escape_ics_text(loc)));
    }
    if let Some(ref org) = event.organizer {
        lines.push(format!("ORGANIZER:mailto:{}", org.email));
    }
    for att in &event.attendees {
        let partstat = match att.status {
            RsvpStatus::Accepted => "ACCEPTED",
            RsvpStatus::Tentative => "TENTATIVE",
            RsvpStatus::Declined => "DECLINED",
            RsvpStatus::NeedsAction => "NEEDS-ACTION",
        };
        lines.push(format!("ATTENDEE;PARTSTAT={partstat}:mailto:{}", att.email));
    }
    if let Some(ref rr) = event.recurrence {
        lines.push(format!("RRULE:{}", rr.raw_rrule));
    }
    lines.push("END:VEVENT".to_string());
    lines.push("END:VCALENDAR".to_string());
    lines.join("\r\n") + "\r\n"
}

/// Expands a recurring [`CalendarEvent`] into concrete occurrence start/end timestamps
/// within `[window_start, window_end]` (capped at 366 occurrences for safety).
#[must_use]
pub fn expand_rrule_occurrences(
    event: &CalendarEvent,
    window_start: TimestampMs,
    window_end: TimestampMs,
) -> Vec<(TimestampMs, TimestampMs)> {
    let duration = (event.end_at - event.start_at).max(0);
    let Some(ref rule) = event.recurrence else {
        if event.end_at >= window_start && event.start_at <= window_end {
            return vec![(event.start_at, event.end_at)];
        }
        return Vec::new();
    };

    let interval = rule.interval.max(1) as i64;
    let max_count = rule.count.unwrap_or(366).min(366) as usize;
    let until = rule.until.unwrap_or(window_end).min(window_end);

    let mut out = Vec::new();
    let mut current = match DateTime::from_timestamp_millis(event.start_at) {
        Some(dt) => dt,
        None => return out,
    };

    for _ in 0..max_count {
        let cur_ms = current.timestamp_millis();
        if cur_ms > until {
            break;
        }
        let end_ms = cur_ms + duration;
        if end_ms >= window_start && cur_ms <= window_end {
            out.push((cur_ms, end_ms));
        }

        current = match rule.frequency {
            RecurrenceFrequency::Daily => current + ChronoDuration::days(interval),
            RecurrenceFrequency::Weekly => current + ChronoDuration::weeks(interval),
            RecurrenceFrequency::Monthly => add_months(current, interval as u32),
            RecurrenceFrequency::Yearly => add_months(current, (interval * 12) as u32),
        };
    }

    out
}

fn add_months(dt: DateTime<Utc>, months: u32) -> DateTime<Utc> {
    let total_months = (dt.year() as i64) * 12 + (dt.month0() as i64) + i64::from(months);
    let new_year = (total_months / 12) as i32;
    let new_month = (total_months % 12) as u32 + 1;
    let day = dt.day().min(days_in_month(new_year, new_month));
    let date = NaiveDate::from_ymd_opt(new_year, new_month, day).unwrap_or_else(|| dt.date_naive());
    let naive = date.and_time(dt.time());
    DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Unified Calendar sync client supporting Local (`CalendarStore`), Google Calendar API v3,
/// and Microsoft Graph Calendar.
pub struct CalendarSyncClient {
    store: Arc<dyn CalendarStore>,
    graph: Arc<GraphMailClient>,
    google_base_url: String,
    ssrf_policy: SsrfPolicy,
}

impl CalendarSyncClient {
    #[must_use]
    pub fn new(store: Arc<dyn CalendarStore>, graph: Arc<GraphMailClient>) -> Self {
        Self {
            store,
            graph,
            google_base_url: GOOGLE_CALENDAR_V3_BASE.to_string(),
            ssrf_policy: SsrfPolicy::Strict,
        }
    }

    #[must_use]
    pub fn with_google_base_url(
        mut self,
        base_url: impl Into<String>,
        ssrf_policy: SsrfPolicy,
    ) -> Self {
        self.google_base_url = base_url.into().trim_end_matches('/').to_string();
        self.ssrf_policy = ssrf_policy;
        self
    }

    /// Syncs Google Calendars and events in `[start_ms, end_ms]` into `CalendarStore`.
    pub async fn sync_google_calendar(
        &self,
        account_id: &AccountId,
        access_token: &SecretString,
        start_ms: TimestampMs,
        end_ms: TimestampMs,
    ) -> PoolbResult<Vec<CalendarEvent>> {
        let list_url = format!("{}/users/me/calendarList", self.google_base_url);
        let (parsed, client) = build_ssrf_pinned_client(
            &list_url,
            true,
            Duration::from_secs(20),
            self.ssrf_policy,
        )
        .await?;

        let resp = client
            .get(parsed)
            .bearer_auth(access_token.expose_secret())
            .header(ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("Google CalendarList fetch failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(PoolbError::Protocol(format!(
                "Google CalendarList returned HTTP {}",
                resp.status().as_u16()
            )));
        }

        let cal_list: GoogleCalendarListDto = resp
            .json()
            .await
            .map_err(|e| PoolbError::Protocol(format!("invalid Google CalendarList JSON: {e}")))?;

        let time_min = DateTime::from_timestamp_millis(start_ms)
            .unwrap_or_else(Utc::now)
            .to_rfc3339();
        let time_max = DateTime::from_timestamp_millis(end_ms)
            .unwrap_or_else(Utc::now)
            .to_rfc3339();

        let mut all_events = Vec::new();
        for cal in cal_list.items {
            let local_cal_id = format!("gcal_{}", cal.id);
            let model = Calendar {
                id: local_cal_id.clone(),
                account_id: Some(account_id.clone()),
                source: CalendarSource::Google,
                remote_id: Some(cal.id.clone()),
                name: cal.summary,
                color_hex: cal.background_color.unwrap_or_else(|| "#0A84FF".to_string()),
                is_primary: cal.primary,
                is_visible: true,
                is_read_only: cal.access_role.as_deref() == Some("reader"),
                time_zone: cal.time_zone,
            };
            self.store.upsert_calendar(&model).await?;

            let events_url = format!(
                "{}/calendars/{}/events?singleEvents=true&timeMin={}&timeMax={}&maxResults=250",
                self.google_base_url, cal.id, time_min, time_max
            );
            let (ev_url, ev_client) = build_ssrf_pinned_client(
                &events_url,
                true,
                Duration::from_secs(20),
                self.ssrf_policy,
            )
            .await?;

            let ev_resp = ev_client
                .get(ev_url)
                .bearer_auth(access_token.expose_secret())
                .header(ACCEPT, "application/json")
                .send()
                .await
                .map_err(|e| PoolbError::Network(format!("Google Calendar events failed: {e}")))?;
            if !ev_resp.status().is_success() {
                continue;
            }

            let dto: GoogleEventsListDto = ev_resp
                .json()
                .await
                .map_err(|e| PoolbError::Protocol(format!("invalid Google events JSON: {e}")))?;

            let now = now_ms();
            for item in dto.items {
                let (ev_start, all_day) = parse_google_dt(&item.start).unwrap_or((start_ms, false));
                let (ev_end, _) = parse_google_dt(&item.end).unwrap_or((ev_start + 3_600_000, all_day));
                let event = CalendarEvent {
                    id: format!("gcal_ev_{}", item.id),
                    calendar_id: local_cal_id.clone(),
                    account_id: Some(account_id.clone()),
                    source: CalendarSource::Google,
                    remote_id: Some(item.id),
                    remote_etag: item.etag,
                    ical_uid: item.ical_uid,
                    title: item.summary.unwrap_or_else(|| "(No title)".to_string()),
                    description: item.description,
                    location: item.location,
                    meeting_url: item.hangout_link,
                    start_at: ev_start,
                    end_at: ev_end,
                    all_day,
                    time_zone: item.start.time_zone,
                    recurrence: None,
                    recurrence_master_id: None,
                    attendees: item
                        .attendees
                        .into_iter()
                        .map(|a| Attendee {
                            email: a.email,
                            name: a.display_name,
                            status: parse_partstat(a.response_status.as_deref().unwrap_or("")),
                            is_organizer: a.organizer,
                            is_optional: a.optional,
                            is_self: a.is_self,
                        })
                        .collect(),
                    organizer: item
                        .organizer
                        .map(|o| EmailAddress::new(o.email, o.display_name)),
                    my_rsvp: None,
                    look: CalendarEventLook::Standard,
                    is_cancelled: item.status.as_deref() == Some("cancelled"),
                    reminder_minutes: Some(15),
                    linked_message_id: None,
                    color_override: None,
                    can_edit: !model.is_read_only,
                    created_at: now,
                    updated_at: now,
                };
                self.store.upsert_event(&event).await?;
                all_events.push(event);
            }
        }

        Ok(all_events)
    }

    /// Syncs Microsoft Outlook Calendars & events in `[start_ms, end_ms]` into `CalendarStore`.
    pub async fn sync_outlook_calendar(
        &self,
        account_id: &AccountId,
        access_token: &SecretString,
        start_ms: TimestampMs,
        end_ms: TimestampMs,
    ) -> PoolbResult<Vec<CalendarEvent>> {
        let calendars = self.graph.list_calendars(account_id, access_token).await?;
        let mut all_events = Vec::new();
        for cal in calendars {
            self.store.upsert_calendar(&cal).await?;
            if let Some(ref remote_id) = cal.remote_id {
                let events = self
                    .graph
                    .list_calendar_events(
                        account_id,
                        &cal.id,
                        remote_id,
                        start_ms,
                        end_ms,
                        access_token,
                    )
                    .await?;
                for ev in events {
                    self.store.upsert_event(&ev).await?;
                    all_events.push(ev);
                }
            }
        }
        Ok(all_events)
    }

    /// Updates local RSVP status for an event (and patches Google Calendar when applicable).
    pub async fn rsvp_event(
        &self,
        event_id: &EventId,
        status: RsvpStatus,
        access_token: Option<&SecretString>,
        self_email: Option<&str>,
    ) -> PoolbResult<()> {
        self.store.update_rsvp(event_id, status).await?;

        if let (Some(token), Some(email), Ok(Some(ev))) =
            (access_token, self_email, self.store.get_event(event_id).await)
            && ev.source == CalendarSource::Google
            && let Some(ref remote_id) = ev.remote_id
        {
            let url = format!(
                "{}/calendars/primary/events/{remote_id}",
                self.google_base_url
            );
            let (parsed, client) =
                build_ssrf_pinned_client(&url, true, Duration::from_secs(15), self.ssrf_policy)
                    .await?;
            let resp_str = match status {
                RsvpStatus::Accepted => "accepted",
                RsvpStatus::Tentative => "tentative",
                RsvpStatus::Declined => "declined",
                RsvpStatus::NeedsAction => "needsAction",
            };
            let payload: Value = json!({
                "attendees": [{ "email": email, "responseStatus": resp_str }]
            });
            let _ = client
                .patch(parsed)
                .bearer_auth(token.expose_secret())
                .header(CONTENT_TYPE, "application/json")
                .json(&payload)
                .send()
                .await;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct GoogleCalendarListDto {
    #[serde(default)]
    items: Vec<GoogleCalendarItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleCalendarItem {
    id: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    background_color: Option<String>,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    access_role: Option<String>,
    #[serde(default)]
    time_zone: Option<String>,
}

#[derive(Deserialize)]
struct GoogleEventsListDto {
    #[serde(default)]
    items: Vec<GoogleEventItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleDateTimeDto {
    date_time: Option<String>,
    date: Option<String>,
    time_zone: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleAttendeeDto {
    email: String,
    display_name: Option<String>,
    response_status: Option<String>,
    #[serde(default)]
    organizer: bool,
    #[serde(default)]
    optional: bool,
    #[serde(default, rename = "self")]
    is_self: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleEventItem {
    id: String,
    etag: Option<String>,
    #[serde(rename = "iCalUID")]
    ical_uid: Option<String>,
    summary: Option<String>,
    description: Option<String>,
    location: Option<String>,
    hangout_link: Option<String>,
    status: Option<String>,
    start: GoogleDateTimeDto,
    end: GoogleDateTimeDto,
    organizer: Option<GoogleAttendeeDto>,
    #[serde(default)]
    attendees: Vec<GoogleAttendeeDto>,
}

fn parse_google_dt(dt: &GoogleDateTimeDto) -> Option<(TimestampMs, bool)> {
    if let Some(ref rfc) = dt.date_time
        && let Ok(parsed) = DateTime::parse_from_rfc3339(rfc)
    {
        return Some((parsed.timestamp_millis(), false));
    }
    if let Some(ref d) = dt.date
        && let Ok(naive) = NaiveDate::parse_from_str(d, "%Y-%m-%d")
    {
        let ts = naive
            .and_hms_opt(0, 0, 0)?
            .and_utc()
            .timestamp_millis();
        return Some((ts, true));
    }
    None
}

fn partial_dt_to_ms(p: &PartialDateTime) -> (TimestampMs, bool) {
    let year = i32::from(p.year.unwrap_or(1970));
    let month = u32::from(p.month.unwrap_or(1));
    let day = u32::from(p.day.unwrap_or(1));
    let all_day = p.hour.is_none();
    let hour = u32::from(p.hour.unwrap_or(0));
    let minute = u32::from(p.minute.unwrap_or(0));
    let second = u32::from(p.second.unwrap_or(0));

    let date = NaiveDate::from_ymd_opt(year, month, day)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).expect("epoch"));
    let dt = NaiveDateTime::new(
        date,
        chrono::NaiveTime::from_hms_opt(hour, minute, second).unwrap_or_default(),
    );
    let mut ts = dt.and_utc().timestamp_millis();
    if let Some(tz_h) = p.tz_hour {
        let offset_ms = (i64::from(tz_h) * 3600 + i64::from(p.tz_minute.unwrap_or(0)) * 60) * 1000;
        if p.tz_minus {
            ts += offset_ms;
        } else {
            ts -= offset_ms;
        }
    }
    (ts, all_day)
}

fn parse_partstat(raw: &str) -> RsvpStatus {
    match raw.trim().to_ascii_uppercase().as_str() {
        "ACCEPTED" => RsvpStatus::Accepted,
        "TENTATIVE" => RsvpStatus::Tentative,
        "DECLINED" => RsvpStatus::Declined,
        _ => RsvpStatus::NeedsAction,
    }
}

fn format_ics_utc(ts_ms: TimestampMs) -> String {
    DateTime::from_timestamp_millis(ts_ms)
        .unwrap_or_else(Utc::now)
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

fn escape_ics_text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
}
