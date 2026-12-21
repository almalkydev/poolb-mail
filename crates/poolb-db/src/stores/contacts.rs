//! `ContactStore` and `NoteBookmarkStore` trait implementations on `PoolbDb`.

use async_trait::async_trait;
use chrono::{Datelike, NaiveDate, Utc};
use poolb_core::{
    Bookmark, BookmarkId, Contact, ContactGroup, ContactId, ContactStore, Note, NoteBookmarkStore,
    NoteId, PoolbError, PoolbResult, now_ms,
};
use rusqlite::{OptionalExtension, params, types::Value};

use crate::PoolbDb;
use crate::codec::{enum_to_db, from_json, from_json_or_default, map_sql_err, to_json};
use crate::search::escape_like;

/// Computes days until the next occurrence of a birthday (`YYYY-MM-DD` or `--MM-DD`).
fn days_until_birthday(birthday: &str, today: NaiveDate) -> Option<i64> {
    let trimmed = birthday.trim();
    let (month, day) = if let Some(rest) = trimmed.strip_prefix("--") {
        let mut parts = rest.split('-');
        let m: u32 = parts.next()?.parse().ok()?;
        let d: u32 = parts.next()?.parse().ok()?;
        (m, d)
    } else {
        let mut parts = trimmed.split('-');
        let _y: i32 = parts.next()?.parse().ok()?;
        let m: u32 = parts.next()?.parse().ok()?;
        let d: u32 = parts.next()?.parse().ok()?;
        (m, d)
    };

    let make_date = |year: i32| -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(year, month, day).or_else(|| {
            if month == 2 && day == 29 {
                NaiveDate::from_ymd_opt(year, 2, 28)
            } else {
                None
            }
        })
    };

    let this_year = make_date(today.year())?;
    let next_occ = if this_year >= today {
        this_year
    } else {
        make_date(today.year() + 1)?
    };
    Some((next_occ - today).num_days())
}

#[async_trait]
impl ContactStore for PoolbDb {
    async fn list_contacts(
        &self,
        group: ContactGroup,
        search: Option<&str>,
        limit: u32,
    ) -> PoolbResult<Vec<Contact>> {
        let search = search.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let limit = if limit == 0 { 200 } else { limit.min(2000) };

        self.engine
            .read(move |conn| {
                let mut params: Vec<Value> = Vec::new();
                let mut where_parts: Vec<String> = vec!["is_hidden = 0".to_string()];

                match group {
                    ContactGroup::All => {}
                    ContactGroup::Starred => {
                        where_parts.push("(is_starred = 1 OR is_vip = 1)".to_string());
                    }
                    ContactGroup::Frequent => {
                        where_parts.push("frequency > 0".to_string());
                    }
                    ContactGroup::Recent => {
                        where_parts.push("last_contacted_at IS NOT NULL".to_string());
                    }
                    ContactGroup::Saved => {
                        where_parts.push("source IN ('poolb', 'imported')".to_string());
                    }
                    ContactGroup::FromMail => {
                        where_parts.push("source = 'mail_mined'".to_string());
                    }
                    ContactGroup::UpcomingBirthdays => {
                        where_parts.push("birthday IS NOT NULL AND birthday != ''".to_string());
                    }
                }

                if let Some(ref q) = search {
                    let pattern = format!("%{}%", escape_like(&q.to_ascii_lowercase()));
                    params.push(Value::Text(pattern.clone()));
                    let p1 = format!("?{}", params.len());
                    params.push(Value::Text(pattern.clone()));
                    let p2 = format!("?{}", params.len());
                    params.push(Value::Text(pattern.clone()));
                    let p3 = format!("?{}", params.len());
                    params.push(Value::Text(pattern));
                    let p4 = format!("?{}", params.len());
                    where_parts.push(format!(
                        "(LOWER(display_name) LIKE {p1} ESCAPE '\\' \
                          OR LOWER(COALESCE(primary_email, '')) LIKE {p2} ESCAPE '\\' \
                          OR LOWER(COALESCE(company, '')) LIKE {p3} ESCAPE '\\' \
                          OR LOWER(payload_json) LIKE {p4} ESCAPE '\\')"
                    ));
                }

                let order_sql = match group {
                    ContactGroup::Frequent => "frequency DESC, last_contacted_at DESC, display_name COLLATE NOCASE ASC",
                    ContactGroup::Recent => "last_contacted_at DESC, display_name COLLATE NOCASE ASC",
                    _ => "is_vip DESC, is_starred DESC, frequency DESC, display_name COLLATE NOCASE ASC",
                };

                let sql = if group == ContactGroup::UpcomingBirthdays {
                    format!(
                        "SELECT payload_json FROM contacts WHERE {} ORDER BY display_name COLLATE NOCASE ASC",
                        where_parts.join(" AND ")
                    )
                } else {
                    params.push(Value::Integer(i64::from(limit)));
                    let p_limit = format!("?{}", params.len());
                    format!(
                        "SELECT payload_json FROM contacts WHERE {} ORDER BY {} LIMIT {}",
                        where_parts.join(" AND "),
                        order_sql,
                        p_limit
                    )
                };

                let mut stmt = conn.prepare(&sql).map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(rusqlite::params_from_iter(params), |row| {
                        row.get::<_, String>(0)
                    })
                    .map_err(map_sql_err)?;

                let mut contacts = Vec::new();
                for item in rows {
                    let json = item.map_err(map_sql_err)?;
                    contacts.push(from_json::<Contact>(&json)?);
                }

                if group == ContactGroup::UpcomingBirthdays {
                    let today = Utc::now().date_naive();
                    let mut upcoming: Vec<(i64, Contact)> = contacts
                        .into_iter()
                        .filter_map(|c| {
                            let bday = c.birthday.as_deref()?;
                            let days = days_until_birthday(bday, today)?;
                            (days <= 14).then_some((days, c))
                        })
                        .collect();
                    upcoming.sort_by(|(d1, c1), (d2, c2)| {
                        d1.cmp(d2)
                            .then_with(|| c1.display_name.to_lowercase().cmp(&c2.display_name.to_lowercase()))
                    });
                    upcoming.truncate(limit as usize);
                    return Ok(upcoming.into_iter().map(|(_, c)| c).collect());
                }

                Ok(contacts)
            })
            .await
    }

    async fn get_contact(&self, id: &ContactId) -> PoolbResult<Option<Contact>> {
        let id = id.clone();
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached("SELECT payload_json FROM contacts WHERE id = ?1")
                    .map_err(map_sql_err)?;
                let json: Option<String> = stmt
                    .query_row(params![id], |row| row.get(0))
                    .optional()
                    .map_err(map_sql_err)?;
                json.map(|j| from_json::<Contact>(&j)).transpose()
            })
            .await
    }

    async fn find_by_email(&self, email: &str) -> PoolbResult<Option<Contact>> {
        let email_lower = email.trim().to_ascii_lowercase();
        if email_lower.is_empty() {
            return Ok(None);
        }
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT payload_json FROM contacts WHERE primary_email_lower = ?1 LIMIT 1",
                    )
                    .map_err(map_sql_err)?;
                if let Some(json) = stmt
                    .query_row(params![email_lower], |row| row.get::<_, String>(0))
                    .optional()
                    .map_err(map_sql_err)?
                {
                    return Ok(Some(from_json::<Contact>(&json)?));
                }

                // Fallback search across secondary email addresses
                let pattern = format!("%{}%", escape_like(&email_lower));
                let mut fallback = conn
                    .prepare_cached(
                        "SELECT payload_json FROM contacts
                         WHERE LOWER(payload_json) LIKE ?1 ESCAPE '\\'
                         LIMIT 25",
                    )
                    .map_err(map_sql_err)?;
                let rows = fallback
                    .query_map(params![pattern], |row| row.get::<_, String>(0))
                    .map_err(map_sql_err)?;
                for item in rows {
                    let json = item.map_err(map_sql_err)?;
                    let contact: Contact = from_json(&json)?;
                    if contact
                        .emails
                        .iter()
                        .any(|e| e.value.trim().eq_ignore_ascii_case(&email_lower))
                    {
                        return Ok(Some(contact));
                    }
                }
                Ok(None)
            })
            .await
    }

    async fn upsert_contact(&self, contact: &Contact) -> PoolbResult<()> {
        let c = contact.clone();
        self.engine
            .write_interactive(move |conn| {
                let source = enum_to_db(&c.source)?;
                let primary_lower = c
                    .primary_email
                    .as_deref()
                    .map(|e| e.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty());
                let payload_json = to_json(&c)?;

                conn.execute(
                    "INSERT INTO contacts (
                        id, source, display_name, primary_email, primary_email_lower,
                        company, birthday, is_vip, is_starred, is_hidden, frequency,
                        last_contacted_at, created_at, updated_at, payload_json
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5,
                        ?6, ?7, ?8, ?9, ?10, ?11,
                        ?12, ?13, ?14, ?15
                     )
                     ON CONFLICT(id) DO UPDATE SET
                        source = excluded.source,
                        display_name = excluded.display_name,
                        primary_email = excluded.primary_email,
                        primary_email_lower = excluded.primary_email_lower,
                        company = excluded.company,
                        birthday = excluded.birthday,
                        is_vip = excluded.is_vip,
                        is_starred = excluded.is_starred,
                        is_hidden = excluded.is_hidden,
                        frequency = excluded.frequency,
                        last_contacted_at = excluded.last_contacted_at,
                        created_at = excluded.created_at,
                        updated_at = excluded.updated_at,
                        payload_json = excluded.payload_json",
                    params![
                        c.id,
                        source,
                        c.display_name,
                        c.primary_email,
                        primary_lower,
                        c.company,
                        c.birthday,
                        i64::from(c.is_vip),
                        i64::from(c.is_starred),
                        i64::from(c.is_hidden),
                        i64::from(c.frequency),
                        c.last_contacted_at,
                        c.created_at,
                        c.updated_at,
                        payload_json,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_contact(&self, id: &ContactId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM contacts WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn set_starred(&self, id: &ContactId, starred: bool) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                let Some(raw) = conn
                    .query_row(
                        "SELECT payload_json FROM contacts WHERE id = ?1",
                        params![id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .map_err(map_sql_err)?
                else {
                    return Err(PoolbError::NotFound(format!("contact {id}")));
                };
                let mut contact: Contact = from_json(&raw)?;
                contact.is_starred = starred;
                contact.updated_at = now_ms();
                let updated_json = to_json(&contact)?;
                conn.execute(
                    "UPDATE contacts SET is_starred = ?2, updated_at = ?3, payload_json = ?4 WHERE id = ?1",
                    params![id, i64::from(starred), contact.updated_at, updated_json],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn set_hidden(&self, id: &ContactId, hidden: bool) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                let Some(raw) = conn
                    .query_row(
                        "SELECT payload_json FROM contacts WHERE id = ?1",
                        params![id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .map_err(map_sql_err)?
                else {
                    return Err(PoolbError::NotFound(format!("contact {id}")));
                };
                let mut contact: Contact = from_json(&raw)?;
                contact.is_hidden = hidden;
                contact.updated_at = now_ms();
                let updated_json = to_json(&contact)?;
                conn.execute(
                    "UPDATE contacts SET is_hidden = ?2, updated_at = ?3, payload_json = ?4 WHERE id = ?1",
                    params![id, i64::from(hidden), contact.updated_at, updated_json],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }
}

#[async_trait]
impl NoteBookmarkStore for PoolbDb {
    async fn list_notes(&self, search: Option<&str>) -> PoolbResult<Vec<Note>> {
        let search = search.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        self.engine
            .read(move |conn| {
                let (sql, params): (String, Vec<Value>) = if let Some(ref q) = search {
                    let pat = format!("%{}%", escape_like(&q.to_ascii_lowercase()));
                    (
                        "SELECT id, title, text, preview, is_pinned, linked_message_id, tags_json, created_at, updated_at
                         FROM notes
                         WHERE LOWER(title) LIKE ?1 ESCAPE '\\'
                            OR LOWER(text) LIKE ?2 ESCAPE '\\'
                            OR LOWER(tags_json) LIKE ?3 ESCAPE '\\'
                         ORDER BY is_pinned DESC, updated_at DESC"
                            .to_string(),
                        vec![Value::Text(pat.clone()), Value::Text(pat.clone()), Value::Text(pat)],
                    )
                } else {
                    (
                        "SELECT id, title, text, preview, is_pinned, linked_message_id, tags_json, created_at, updated_at
                         FROM notes
                         ORDER BY is_pinned DESC, updated_at DESC"
                            .to_string(),
                        Vec::new(),
                    )
                };

                let mut stmt = conn.prepare(&sql).map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(rusqlite::params_from_iter(params), |row| {
                        let tags_json: String = row.get(6)?;
                        Ok(Note {
                            id: row.get(0)?,
                            title: row.get(1)?,
                            text: row.get(2)?,
                            preview: row.get(3)?,
                            is_pinned: row.get::<_, i64>(4)? != 0,
                            linked_message_id: row.get(5)?,
                            tags: from_json_or_default(&tags_json),
                            created_at: row.get(7)?,
                            updated_at: row.get(8)?,
                        })
                    })
                    .map_err(map_sql_err)?;
                let mut notes = Vec::new();
                for item in rows {
                    notes.push(item.map_err(map_sql_err)?);
                }
                Ok(notes)
            })
            .await
    }

    async fn get_note(&self, id: &NoteId) -> PoolbResult<Option<Note>> {
        let id = id.clone();
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, title, text, preview, is_pinned, linked_message_id, tags_json, created_at, updated_at
                         FROM notes WHERE id = ?1",
                    )
                    .map_err(map_sql_err)?;
                stmt.query_row(params![id], |row| {
                    let tags_json: String = row.get(6)?;
                    Ok(Note {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        text: row.get(2)?,
                        preview: row.get(3)?,
                        is_pinned: row.get::<_, i64>(4)? != 0,
                        linked_message_id: row.get(5)?,
                        tags: from_json_or_default(&tags_json),
                        created_at: row.get(7)?,
                        updated_at: row.get(8)?,
                    })
                })
                .optional()
                .map_err(map_sql_err)
            })
            .await
    }

    async fn upsert_note(&self, note: &Note) -> PoolbResult<()> {
        let n = note.clone();
        self.engine
            .write_interactive(move |conn| {
                let tags_json = to_json(&n.tags)?;
                conn.execute(
                    "INSERT INTO notes (
                        id, title, text, preview, is_pinned, linked_message_id,
                        tags_json, created_at, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        text = excluded.text,
                        preview = excluded.preview,
                        is_pinned = excluded.is_pinned,
                        linked_message_id = excluded.linked_message_id,
                        tags_json = excluded.tags_json,
                        created_at = excluded.created_at,
                        updated_at = excluded.updated_at",
                    params![
                        n.id,
                        n.title,
                        n.text,
                        n.preview,
                        i64::from(n.is_pinned),
                        n.linked_message_id,
                        tags_json,
                        n.created_at,
                        n.updated_at,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_note(&self, id: &NoteId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM notes WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_bookmarks(
        &self,
        search: Option<&str>,
        folder: Option<&str>,
    ) -> PoolbResult<Vec<Bookmark>> {
        let search = search.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let folder = folder.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

        self.engine
            .read(move |conn| {
                let mut params: Vec<Value> = Vec::new();
                let mut where_parts: Vec<String> = Vec::new();

                if let Some(ref f) = folder {
                    params.push(Value::Text(f.clone()));
                    where_parts.push(format!("folder = ?{}", params.len()));
                }
                if let Some(ref q) = search {
                    let pat = format!("%{}%", escape_like(&q.to_ascii_lowercase()));
                    params.push(Value::Text(pat.clone()));
                    let p1 = format!("?{}", params.len());
                    params.push(Value::Text(pat.clone()));
                    let p2 = format!("?{}", params.len());
                    params.push(Value::Text(pat.clone()));
                    let p3 = format!("?{}", params.len());
                    params.push(Value::Text(pat.clone()));
                    let p4 = format!("?{}", params.len());
                    params.push(Value::Text(pat));
                    let p5 = format!("?{}", params.len());
                    where_parts.push(format!(
                        "(LOWER(title) LIKE {p1} ESCAPE '\\' \
                          OR LOWER(COALESCE(url, '')) LIKE {p2} ESCAPE '\\' \
                          OR LOWER(excerpt) LIKE {p3} ESCAPE '\\' \
                          OR LOWER(note) LIKE {p4} ESCAPE '\\' \
                          OR LOWER(tags_json) LIKE {p5} ESCAPE '\\')"
                    ));
                }

                let where_sql = if where_parts.is_empty() {
                    "1 = 1".to_string()
                } else {
                    where_parts.join(" AND ")
                };

                let sql = format!(
                    "SELECT id, title, url, excerpt, favicon_url, email_ref_json, note,
                            tags_json, folder, created_at, updated_at
                     FROM bookmarks
                     WHERE {where_sql}
                     ORDER BY created_at DESC"
                );
                let mut stmt = conn.prepare(&sql).map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(rusqlite::params_from_iter(params), |row| {
                        let email_ref_json: Option<String> = row.get(5)?;
                        let tags_json: String = row.get(7)?;
                        Ok(Bookmark {
                            id: row.get(0)?,
                            title: row.get(1)?,
                            url: row.get(2)?,
                            excerpt: row.get(3)?,
                            favicon_url: row.get(4)?,
                            email_ref: email_ref_json.and_then(|s| serde_json::from_str(&s).ok()),
                            note: row.get(6)?,
                            tags: from_json_or_default(&tags_json),
                            folder: row.get(8)?,
                            created_at: row.get(9)?,
                            updated_at: row.get(10)?,
                        })
                    })
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(item.map_err(map_sql_err)?);
                }
                Ok(out)
            })
            .await
    }

    async fn get_bookmark(&self, id: &BookmarkId) -> PoolbResult<Option<Bookmark>> {
        let id = id.clone();
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, title, url, excerpt, favicon_url, email_ref_json, note,
                                tags_json, folder, created_at, updated_at
                         FROM bookmarks WHERE id = ?1",
                    )
                    .map_err(map_sql_err)?;
                stmt.query_row(params![id], |row| {
                    let email_ref_json: Option<String> = row.get(5)?;
                    let tags_json: String = row.get(7)?;
                    Ok(Bookmark {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        url: row.get(2)?,
                        excerpt: row.get(3)?,
                        favicon_url: row.get(4)?,
                        email_ref: email_ref_json.and_then(|s| serde_json::from_str(&s).ok()),
                        note: row.get(6)?,
                        tags: from_json_or_default(&tags_json),
                        folder: row.get(8)?,
                        created_at: row.get(9)?,
                        updated_at: row.get(10)?,
                    })
                })
                .optional()
                .map_err(map_sql_err)
            })
            .await
    }

    async fn upsert_bookmark(&self, bookmark: &Bookmark) -> PoolbResult<()> {
        let b = bookmark.clone();
        self.engine
            .write_interactive(move |conn| {
                let email_ref_json = b.email_ref.as_ref().map(to_json).transpose()?;
                let tags_json = to_json(&b.tags)?;
                conn.execute(
                    "INSERT INTO bookmarks (
                        id, title, url, excerpt, favicon_url, email_ref_json,
                        note, tags_json, folder, created_at, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        url = excluded.url,
                        excerpt = excluded.excerpt,
                        favicon_url = excluded.favicon_url,
                        email_ref_json = excluded.email_ref_json,
                        note = excluded.note,
                        tags_json = excluded.tags_json,
                        folder = excluded.folder,
                        created_at = excluded.created_at,
                        updated_at = excluded.updated_at",
                    params![
                        b.id,
                        b.title,
                        b.url,
                        b.excerpt,
                        b.favicon_url,
                        email_ref_json,
                        b.note,
                        tags_json,
                        b.folder,
                        b.created_at,
                        b.updated_at,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_bookmark(&self, id: &BookmarkId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM bookmarks WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }
}
