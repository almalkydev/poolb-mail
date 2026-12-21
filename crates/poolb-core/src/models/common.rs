//! Common identifier aliases, email address helpers, pagination, and color palettes.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub type AccountId = String;
pub type WorkspaceId = String;
pub type FolderId = String;
pub type ThreadId = String;
pub type MessageId = String;
pub type DraftId = String;
pub type OutboxId = String;
pub type LabelKey = String;
pub type RuleId = String;
pub type SignatureId = String;
pub type TemplateId = String;
pub type CalendarId = String;
pub type EventId = String;
pub type ContactId = String;
pub type NoteId = String;
pub type BookmarkId = String;
pub type ChatSessionId = String;
pub type ChatMessageId = String;
pub type ApprovalId = String;
pub type TimestampMs = i64;

/// Generates a time-sortable UUIDv7 string identifier.
#[must_use]
pub fn new_id() -> String {
    Uuid::now_v7().to_string()
}

/// Returns current UTC Unix timestamp in milliseconds.
#[must_use]
pub fn now_ms() -> TimestampMs {
    chrono::Utc::now().timestamp_millis()
}

/// Structured RFC 5322 email address with optional display name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct EmailAddress {
    pub name: Option<String>,
    pub email: String,
}

impl EmailAddress {
    #[must_use]
    pub fn new(email: impl Into<String>, name: Option<String>) -> Self {
        Self {
            name: name.filter(|s| !s.trim().is_empty()),
            email: email.into().trim().to_string(),
        }
    }

    #[must_use]
    pub fn normalized_email(&self) -> String {
        self.email.trim().to_ascii_lowercase()
    }

    #[must_use]
    pub fn local_part(&self) -> &str {
        self.email
            .split_once('@')
            .map_or(self.email.as_str(), |(l, _)| l)
    }

    #[must_use]
    pub fn domain(&self) -> &str {
        self.email
            .split_once('@')
            .map_or("", |(_, d)| d)
    }

    #[must_use]
    pub fn display(&self) -> String {
        match &self.name {
            Some(n) if !n.trim().is_empty() => format!("{} <{}>", n.trim(), self.email),
            _ => self.email.clone(),
        }
    }
}

/// Cursor-based page request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PageRequest {
    pub cursor: Option<String>,
    pub limit: u32,
}

impl Default for PageRequest {
    fn default() -> Self {
        Self {
            cursor: None,
            limit: 50,
        }
    }
}

/// Cursor-based page response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PageResponse<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
    #[ts(type = "number | null")]
    pub total_estimate: Option<u64>,
}

/// 10 user label color presets from the Poolb Mail design system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum LabelColor {
    Coral,
    Orange,
    Amber,
    Green,
    Teal,
    #[default]
    Blue,
    Indigo,
    Violet,
    Rose,
    Slate,
}

impl LabelColor {
    #[must_use]
    pub const fn hex(self) -> &'static str {
        match self {
            Self::Coral => "#E8564A",
            Self::Orange => "#ED731A",
            Self::Amber => "#D69900",
            Self::Green => "#339E4D",
            Self::Teal => "#0D999E",
            Self::Blue => "#2973EB",
            Self::Indigo => "#5B5CE6",
            Self::Violet => "#8C52DB",
            Self::Rose => "#E33D6B",
            Self::Slate => "#7C8594",
        }
    }

    #[must_use]
    pub const fn all() -> [Self; 10] {
        [
            Self::Coral,
            Self::Orange,
            Self::Amber,
            Self::Green,
            Self::Teal,
            Self::Blue,
            Self::Indigo,
            Self::Violet,
            Self::Rose,
            Self::Slate,
        ]
    }
}

/// System palette colors for settings squircles, tabs, badges, and calendar accents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PaletteColor {
    #[default]
    Blue,
    Purple,
    Pink,
    Green,
    Red,
    Orange,
    Yellow,
    Indigo,
    Teal,
    Mint,
    Cyan,
    Brown,
    Gray,
}

impl PaletteColor {
    #[must_use]
    pub const fn hex(self) -> &'static str {
        match self {
            Self::Blue => "#0A84FF",
            Self::Purple => "#BF5AF2",
            Self::Pink => "#FF375F",
            Self::Green => "#30D158",
            Self::Red => "#FF453A",
            Self::Orange => "#FF9F0A",
            Self::Yellow => "#FFD60A",
            Self::Indigo => "#5E5CE6",
            Self::Teal => "#40CBE0",
            Self::Mint => "#66D4CF",
            Self::Cyan => "#64D2FF",
            Self::Brown => "#AC8E68",
            Self::Gray => "#8E8E93",
        }
    }
}
