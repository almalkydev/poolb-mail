//! Multi-account workspaces and focus mode.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::common::{AccountId, WorkspaceId};

/// Logical grouping of accounts with optional notification focus suppression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    pub icon: String,
    pub color_hex: String,
    pub account_ids: Vec<AccountId>,
    pub focus_mode: bool,
    pub show_unread_count: bool,
    pub sort_order: i32,
}
