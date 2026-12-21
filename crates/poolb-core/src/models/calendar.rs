//! Calendar sources, events, recurrence rules, attendees, RSVP, event looks, and timezones.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::common::{AccountId, CalendarId, EmailAddress, EventId, MessageId, TimestampMs};

/// Backing provider for a calendar or event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CalendarSource {
    #[default]
    Local,
    Google,
    Outlook,
    Ics,
}

/// Event attendee RSVP status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RsvpStatus {
    #[default]
    NeedsAction,
    Accepted,
    Tentative,
    Declined,
}

/// Visual rendering look for a calendar event block (`Standard | Awaiting | Free`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CalendarEventLook {
    #[default]
    Standard,
    Awaiting,
    Free,
}

/// RFC 5545 recurrence frequency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum RecurrenceFrequency {
    Daily,
    #[default]
    Weekly,
    Monthly,
    Yearly,
}

/// Structured RFC 5545 recurrence rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecurrenceRule {
    pub raw_rrule: String,
    pub frequency: RecurrenceFrequency,
    pub interval: u32,
    pub count: Option<u32>,
    #[ts(type = "number | null")]
    pub until: Option<TimestampMs>,
    pub by_day: Vec<String>,
    pub by_month_day: Vec<i8>,
}

/// Event attendee with RSVP state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Attendee {
    pub email: String,
    pub name: Option<String>,
    pub status: RsvpStatus,
    pub is_organizer: bool,
    pub is_optional: bool,
    pub is_self: bool,
}

/// User calendar container (local or synced from Google/Outlook).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: CalendarId,
    pub account_id: Option<AccountId>,
    pub source: CalendarSource,
    pub remote_id: Option<String>,
    pub name: String,
    pub color_hex: String,
    pub is_primary: bool,
    pub is_visible: bool,
    pub is_read_only: bool,
    pub time_zone: Option<String>,
}

/// Calendar event model supporting local, Google, Outlook, and inline `.ics` invites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub id: EventId,
    pub calendar_id: CalendarId,
    pub account_id: Option<AccountId>,
    pub source: CalendarSource,
    pub remote_id: Option<String>,
    pub remote_etag: Option<String>,
    pub ical_uid: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub meeting_url: Option<String>,
    #[ts(type = "number")]
    pub start_at: TimestampMs,
    #[ts(type = "number")]
    pub end_at: TimestampMs,
    pub all_day: bool,
    pub time_zone: Option<String>,
    pub recurrence: Option<RecurrenceRule>,
    pub recurrence_master_id: Option<EventId>,
    pub attendees: Vec<Attendee>,
    pub organizer: Option<EmailAddress>,
    pub my_rsvp: Option<RsvpStatus>,
    pub look: CalendarEventLook,
    pub is_cancelled: bool,
    pub reminder_minutes: Option<u32>,
    pub linked_message_id: Option<MessageId>,
    pub color_override: Option<String>,
    pub can_edit: bool,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}

/// Parsed inline `.ics` calendar invitation attached to an email message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CalendarInvite {
    pub ical_uid: String,
    pub method: String,
    pub title: String,
    #[ts(type = "number")]
    pub start_at: TimestampMs,
    #[ts(type = "number")]
    pub end_at: TimestampMs,
    pub all_day: bool,
    pub location: Option<String>,
    pub meeting_url: Option<String>,
    pub organizer: Option<EmailAddress>,
    pub attendees: Vec<Attendee>,
    pub my_rsvp: RsvpStatus,
    pub recurrence_summary: Option<String>,
}

/// Additional secondary timezone column displayed in Day/Week calendar grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ExtraTimeZone {
    pub id: String,
    pub iana_zone: String,
    pub label: String,
    pub sort_order: i32,
}
