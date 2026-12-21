//! `CalendarStore` trait implementation on `PoolbDb`.

use async_trait::async_trait;
use poolb_core::{
    Calendar, CalendarEvent, CalendarId, CalendarSource, CalendarStore, EventId, PoolbError,
    PoolbResult, RsvpStatus, TimestampMs, now_ms,
};
use rusqlite::{OptionalExtension, params, types::Value};

use crate::PoolbDb;
use crate::codec::{db_to_enum, enum_to_db, from_json, map_sql_err, to_json};

#[async_trait]
impl CalendarStore for PoolbDb {
    async fn list_calendars(&self) -> PoolbResult<Vec<Calendar>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, account_id, source, remote_id, name, color_hex,
                                is_primary, is_visible, is_read_only, time_zone
                         FROM calendars
                         ORDER BY is_primary DESC, name COLLATE NOCASE ASC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| {
                        let source_str: String = row.get(2)?;
                        Ok(Calendar {
                            id: row.get(0)?,
                            account_id: row.get(1)?,
                            source: db_to_enum::<CalendarSource>(&source_str),
                            remote_id: row.get(3)?,
                            name: row.get(4)?,
                            color_hex: row.get(5)?,
                            is_primary: row.get::<_, i64>(6)? != 0,
                            is_visible: row.get::<_, i64>(7)? != 0,
                            is_read_only: row.get::<_, i64>(8)? != 0,
                            time_zone: row.get(9)?,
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

    async fn upsert_calendar(&self, calendar: &Calendar) -> PoolbResult<()> {
        let cal = calendar.clone();
        self.engine
            .write_interactive(move |conn| {
                let source = enum_to_db(&cal.source)?;
                conn.execute(
                    "INSERT INTO calendars (
                        id, account_id, source, remote_id, name, color_hex,
                        is_primary, is_visible, is_read_only, time_zone
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                     ON CONFLICT(id) DO UPDATE SET
                        account_id = excluded.account_id,
                        source = excluded.source,
                        remote_id = excluded.remote_id,
                        name = excluded.name,
                        color_hex = excluded.color_hex,
                        is_primary = excluded.is_primary,
                        is_visible = excluded.is_visible,
                        is_read_only = excluded.is_read_only,
                        time_zone = excluded.time_zone",
                    params![
                        cal.id,
                        cal.account_id,
                        source,
                        cal.remote_id,
                        cal.name,
                        cal.color_hex,
                        i64::from(cal.is_primary),
                        i64::from(cal.is_visible),
                        i64::from(cal.is_read_only),
                        cal.time_zone,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_calendar(&self, id: &CalendarId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM calendars WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_events(
        &self,
        start_ms: TimestampMs,
        end_ms: TimestampMs,
        calendar_ids: Option<&[CalendarId]>,
    ) -> PoolbResult<Vec<CalendarEvent>> {
        let cal_ids = calendar_ids.map(|s| s.to_vec());
        self.engine
            .read(move |conn| {
                let mut params: Vec<Value> = vec![Value::Integer(start_ms), Value::Integer(end_ms)];
                let mut sql = String::from(
                    "SELECT payload_json FROM calendar_events
                     WHERE start_at <= ?2 AND (end_at >= ?1 OR rrule IS NOT NULL)",
                );

                if let Some(ref ids) = cal_ids {
                    if ids.is_empty() {
                        return Ok(Vec::new());
                    }
                    let placeholders: Vec<String> = ids
                        .iter()
                        .map(|cid| {
                            params.push(Value::Text(cid.clone()));
                            format!("?{}", params.len())
                        })
                        .collect();
                    sql.push_str(&format!(" AND calendar_id IN ({})", placeholders.join(", ")));
                }
                sql.push_str(" ORDER BY start_at ASC, id ASC");

                let mut stmt = conn.prepare(&sql).map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(rusqlite::params_from_iter(params), |row| {
                        row.get::<_, String>(0)
                    })
                    .map_err(map_sql_err)?;

                let mut events = Vec::new();
                for item in rows {
                    let json = item.map_err(map_sql_err)?;
                    events.push(from_json::<CalendarEvent>(&json)?);
                }
                Ok(events)
            })
            .await
    }

    async fn get_event(&self, id: &EventId) -> PoolbResult<Option<CalendarEvent>> {
        let id = id.clone();
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached("SELECT payload_json FROM calendar_events WHERE id = ?1")
                    .map_err(map_sql_err)?;
                let json: Option<String> = stmt
                    .query_row(params![id], |row| row.get(0))
                    .optional()
                    .map_err(map_sql_err)?;
                json.map(|j| from_json::<CalendarEvent>(&j)).transpose()
            })
            .await
    }

    async fn upsert_event(&self, event: &CalendarEvent) -> PoolbResult<()> {
        let ev = event.clone();
        self.engine
            .write_interactive(move |conn| {
                let source = enum_to_db(&ev.source)?;
                let rrule = ev.recurrence.as_ref().map(|r| r.raw_rrule.clone());
                let rsvp = ev.my_rsvp.as_ref().map(enum_to_db).transpose()?;
                let payload_json = to_json(&ev)?;

                conn.execute(
                    "INSERT INTO calendar_events (
                        id, calendar_id, account_id, source, remote_id, remote_etag, ical_uid,
                        title, start_at, end_at, all_day, rrule, my_rsvp, is_cancelled,
                        linked_message_id, created_at, updated_at, payload_json
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                        ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                        ?15, ?16, ?17, ?18
                     )
                     ON CONFLICT(id) DO UPDATE SET
                        calendar_id = excluded.calendar_id,
                        account_id = excluded.account_id,
                        source = excluded.source,
                        remote_id = excluded.remote_id,
                        remote_etag = excluded.remote_etag,
                        ical_uid = excluded.ical_uid,
                        title = excluded.title,
                        start_at = excluded.start_at,
                        end_at = excluded.end_at,
                        all_day = excluded.all_day,
                        rrule = excluded.rrule,
                        my_rsvp = excluded.my_rsvp,
                        is_cancelled = excluded.is_cancelled,
                        linked_message_id = excluded.linked_message_id,
                        created_at = excluded.created_at,
                        updated_at = excluded.updated_at,
                        payload_json = excluded.payload_json",
                    params![
                        ev.id,
                        ev.calendar_id,
                        ev.account_id,
                        source,
                        ev.remote_id,
                        ev.remote_etag,
                        ev.ical_uid,
                        ev.title,
                        ev.start_at,
                        ev.end_at,
                        i64::from(ev.all_day),
                        rrule,
                        rsvp,
                        i64::from(ev.is_cancelled),
                        ev.linked_message_id,
                        ev.created_at,
                        ev.updated_at,
                        payload_json,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_event(&self, id: &EventId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM calendar_events WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn update_rsvp(&self, event_id: &EventId, status: RsvpStatus) -> PoolbResult<()> {
        let event_id = event_id.clone();
        self.engine
            .write_interactive(move |conn| {
                let json: Option<String> = conn
                    .query_row(
                        "SELECT payload_json FROM calendar_events WHERE id = ?1",
                        params![event_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(map_sql_err)?;

                let Some(raw) = json else {
                    return Err(PoolbError::NotFound(format!("calendar event {event_id}")));
                };

                let mut event: CalendarEvent = from_json(&raw)?;
                event.my_rsvp = Some(status);
                for attendee in &mut event.attendees {
                    if attendee.is_self {
                        attendee.status = status;
                    }
                }
                event.updated_at = now_ms();

                let rsvp_str = enum_to_db(&status)?;
                let updated_json = to_json(&event)?;
                conn.execute(
                    "UPDATE calendar_events
                     SET my_rsvp = ?2, updated_at = ?3, payload_json = ?4
                     WHERE id = ?1",
                    params![event_id, rsvp_str, event.updated_at, updated_json],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }
}
