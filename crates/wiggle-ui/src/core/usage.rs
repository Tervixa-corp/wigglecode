//! What is left of OpenCode's free allowance today, plus 7-day coding
//! streak and session todo metrics read directly from `opencode.db`.

use std::path::PathBuf;

/// Requests per UTC day on the free tier, as measured by the community.
pub const DAILY_LIMIT: u32 = 200;

/// Today's free-model requests against the cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub used: u32,
    pub limit: u32,
}

impl Usage {
    /// Share of the allowance still there, 0-100.
    pub fn percent(&self) -> i32 {
        percent_remaining(self.used, self.limit)
    }
}

#[derive(Debug, Clone)]
pub struct TodoItem {
    pub content: String,
    pub status: String,
}

#[derive(Debug, Clone, Default)]
pub struct DetailedTelemetry {
    pub total_sessions: i64,
    pub requests_today_all: u32,
    pub streak_days: u32,
    /// Monday=0 .. Sunday=6 counts in the current 7-day window.
    pub week_counts: [u32; 7],
    pub week_labels: [&'static str; 7],
}

/// Only Zen's free routes count against the Zen allowance. Requests through
/// kilo, OpenRouter, Unorouter or Vercel are billed by those gateways and must
/// not be charged to the 200/day bucket, so the provider is pinned to
/// `opencode` rather than matching every free model id.
const FREE_REQUESTS: &str = "
    select count(*) from session_message
    where type = 'assistant'
      and time_created >= ?1
      and json_extract(data, '$.model.providerID') = 'opencode'
      and json_extract(data, '$.model.id') like '%free%'";

/// Share left, rounded down so 100% only means "nothing spent yet".
pub fn percent_remaining(used: u32, limit: u32) -> i32 {
    if limit == 0 {
        return 0;
    }
    let left = limit.saturating_sub(used) as u64;
    ((left * 100) / limit as u64) as i32
}

/// The cap to divide by: the baseline unless the environment names another.
pub fn daily_limit() -> u32 {
    std::env::var("WIGGLE_FREE_DAILY_LIMIT")
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(DAILY_LIMIT)
}

/// Where Wiggle keeps its isolated engine sessions, usage metrics, and todos.
pub fn database() -> Option<PathBuf> {
    Some(super::engine_env::engine_db_path())
}

fn day_start_ms() -> i64 {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0) as i64;
    (seconds / 86_400) * 86_400 * 1000
}

fn open_ro() -> Option<rusqlite::Connection> {
    let path = database()?;
    if !path.is_file() {
        return None;
    }
    let conn = rusqlite::Connection::open_with_flags(
        &path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(300));
    Some(conn)
}

/// Read today's usage.
pub fn read() -> Option<Usage> {
    let connection = open_ro()?;
    let used: i64 = connection
        .query_row(FREE_REQUESTS, [day_start_ms()], |row| row.get(0))
        .ok()?;
    Some(Usage {
        used: used.clamp(0, u32::MAX as i64) as u32,
        limit: daily_limit(),
    })
}

/// Read rich session/streak telemetry from OpenCode's SQLite DB (read-only).
pub fn read_telemetry() -> DetailedTelemetry {
    let mut out = DetailedTelemetry {
        week_labels: ["M", "T", "W", "T", "F", "S", "S"],
        ..Default::default()
    };
    let Some(conn) = open_ro() else {
        return out;
    };
    out.total_sessions = conn
        .query_row("select count(*) from session", [], |r| r.get::<_, i64>(0))
        .unwrap_or(0);

    let today_start = day_start_ms();
    out.requests_today_all = conn
        .query_row(
            "select count(*) from session_message where type = 'assistant' and time_created >= ?1",
            [today_start],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as u32;

    // 1970-01-01 was Thursday (index 3 in Mon=0..Sun=6).
    let day_index = today_start / 86_400_000;
    let today_wd = ((day_index + 3).rem_euclid(7)) as usize;
    let week_start_day = day_index - today_wd as i64;

    if let Ok(mut stmt) = conn.prepare(
        "select cast(time_created / 86400000 as integer) as d, count(*) \
         from session_message where type = 'assistant' and time_created >= ?1 group by d",
    ) {
        let min_ms = (day_index - 30) * 86_400_000;
        let mut active_days = std::collections::HashSet::new();
        if let Ok(rows) = stmt.query_map([min_ms], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        }) {
            for row in rows.flatten() {
                let (d, count) = row;
                if count > 0 {
                    active_days.insert(d);
                    if d >= week_start_day && d < week_start_day + 7 {
                        let slot = (d - week_start_day) as usize;
                        out.week_counts[slot] = count.max(0) as u32;
                    }
                }
            }
        }
        let mut streak = 0u32;
        let mut cursor = if active_days.contains(&day_index) {
            day_index
        } else {
            day_index - 1
        };
        while active_days.contains(&cursor) {
            streak += 1;
            cursor -= 1;
        }
        out.streak_days = streak;
    }

    out
}

/// Read session todos written by OpenCode's TodoWrite tool from `opencode.db`.
pub fn read_session_todos(session_id: &str) -> Vec<TodoItem> {
    if session_id.trim().is_empty() {
        return Vec::new();
    }
    let Some(conn) = open_ro() else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "select content, status from todo where session_id = ?1 order by position asc",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([session_id], |r| {
        Ok(TodoItem {
            content: r.get(0)?,
            status: r.get(1)?,
        })
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

pub fn percent(usage: Option<&Usage>) -> i32 {
    usage.map(Usage::percent).unwrap_or(-1)
}

pub fn tip(usage: Option<&Usage>) -> String {
    match usage {
        Some(usage) => format!(
            "{}% left · {} of {} built-in free requests today on this computer · shared by everyone on your network · resets 00:00 UTC",
            usage.percent(),
            usage.used,
            usage.limit
        ),
        None => "free usage unknown · usage log is not readable".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_falls_as_the_day_is_spent() {
        assert_eq!(percent_remaining(0, 200), 100);
        assert_eq!(percent_remaining(50, 200), 75);
        assert_eq!(percent_remaining(199, 200), 0);
        assert_eq!(percent_remaining(200, 200), 0);
        assert_eq!(percent_remaining(500, 200), 0);
        assert_eq!(percent_remaining(0, 0), 0);
    }

    #[test]
    fn the_day_starts_at_utc_midnight() {
        let start = day_start_ms();
        assert_eq!(start % 86_400_000, 0);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        assert!(now - start < 86_400_000);
    }

    #[test]
    fn usage_never_reports_more_than_the_cap() {
        let usage = Usage {
            used: 79,
            limit: 200,
        };
        assert_eq!(usage.percent(), 60);
        assert_eq!(percent(None), -1);
        assert!(tip(None).contains("unknown"));
        assert!(tip(Some(&usage)).contains("60% left"));
        assert!(tip(Some(&usage)).contains("79 of 200"));
        assert!(tip(Some(&usage)).contains("this computer"));
        assert!(tip(Some(&usage)).contains("network"));
    }

    #[test]
    fn only_zen_free_routes_are_counted() {
        assert!(FREE_REQUESTS.contains("'opencode'"));
        for gateway in ["kilo", "openrouter", "unorouter", "vercel"] {
            assert!(!FREE_REQUESTS.contains(gateway));
        }
    }
}
