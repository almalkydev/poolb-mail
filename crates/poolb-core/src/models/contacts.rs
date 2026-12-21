//! Contacts (local + auto-mined), Notes, and Bookmarks.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::common::{
    AccountId, BookmarkId, ContactId, FolderId, MessageId, NoteId, TimestampMs,
};

/// Provenance of a contact record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ContactSource {
    #[default]
    Poolb,
    MailMined,
    Imported,
}

/// Built-in smart contact groups in the Contacts sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ContactGroup {
    #[default]
    All,
    Starred,
    Frequent,
    Recent,
    Saved,
    FromMail,
    UpcomingBirthdays,
}

/// Labeled contact field (e.g. `work`, `personal`, `mobile`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LabeledValue {
    pub label: String,
    pub value: String,
}

/// Structured postal address on a contact card.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ContactAddress {
    pub label: String,
    pub street: String,
    pub city: String,
    pub region: String,
    pub postal_code: String,
    pub country: String,
}

/// Local or auto-mined contact record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub id: ContactId,
    pub source: ContactSource,
    pub display_name: String,
    pub given_name: Option<String>,
    pub family_name: Option<String>,
    pub nickname: Option<String>,
    pub company: Option<String>,
    pub job_title: Option<String>,
    pub primary_email: Option<String>,
    pub emails: Vec<LabeledValue>,
    pub phones: Vec<LabeledValue>,
    pub addresses: Vec<ContactAddress>,
    pub urls: Vec<LabeledValue>,
    /// ISO date (`YYYY-MM-DD`) or yearless (`--MM-DD`).
    pub birthday: Option<String>,
    pub notes: String,
    pub avatar_blob_hash: Option<String>,
    pub is_vip: bool,
    pub is_starred: bool,
    pub is_hidden: bool,
    pub frequency: u32,
    #[ts(type = "number | null")]
    pub last_contacted_at: Option<TimestampMs>,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}

/// Local scratchpad or email-linked note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: NoteId,
    pub title: String,
    pub text: String,
    pub preview: String,
    pub is_pinned: bool,
    pub linked_message_id: Option<MessageId>,
    pub tags: Vec<String>,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}

/// Reference to a bookmarked / saved-for-later email message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkEmailRef {
    pub message_id: MessageId,
    pub account_id: AccountId,
    pub folder_id: FolderId,
    #[ts(type = "number")]
    pub uid: u64,
    pub subject: String,
    pub sender_name: String,
    pub sender_email: String,
    #[ts(type = "number")]
    pub date: TimestampMs,
    pub snippet: String,
}

/// Saved web URL or pinned email bookmark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: BookmarkId,
    pub title: String,
    pub url: Option<String>,
    pub excerpt: String,
    pub favicon_url: Option<String>,
    pub email_ref: Option<BookmarkEmailRef>,
    pub note: String,
    pub tags: Vec<String>,
    pub folder: Option<String>,
    #[ts(type = "number")]
    pub created_at: TimestampMs,
    #[ts(type = "number")]
    pub updated_at: TimestampMs,
}
