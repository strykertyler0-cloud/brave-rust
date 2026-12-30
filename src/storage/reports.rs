//! What Shields stopped, by website and day. It says where the user has been, so it stays
//! on this computer and goes with the history.

use std::collections::HashMap;

use rusqlite::{params, Result};

use super::{Storage, DAY_OF};
use crate::types::{BlockedTotal, DayCount, PrivacyReport, SiteReport, SiteTotal};

/// Older days are of no use to anybody.
const KEPT_DAYS: i64 = 90;
const DAY: i64 = 86_400;
/// So many rows of each list are worth looking at.
const MOST_SITES: i64 = 60;
const MOST_BLOCKED: i64 = 60;

/// What happened on one website since it was last written down.
#[derive(Debug, Default)]
pub struct SiteCount {
    pub ads: u64,
    pub trackers: u64,
    pub upgrades: u64,
    /// By the host that was asked for: whether it is an ad, and how often.
    pub blocked: HashMap<String, (bool, u64)>,
}

impl Storage {
    /// Add to the report of `now`, a time in seconds since 1970.
    pub fn add_to_reports(&self, sites: &HashMap<String, SiteCount>, now: i64) -> Result<()> {
        if sites.is_empty() {
            return Ok(());
        }
        let change = self.conn.unchecked_transaction()?;
        let day = self.day_of(now)?;
        {
            let mut days = self.conn.prepare_cached(
                "INSERT INTO site_days (host, day, ads, trackers, upgrades) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (host, day) DO UPDATE SET ads = ads + excluded.ads,
                     trackers = trackers + excluded.trackers, upgrades = upgrades + excluded.upgrades",
            )?;
            let mut blocked = self.conn.prepare_cached(
                "INSERT INTO site_blocked (host, blocked, is_ad, count, day) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (host, blocked) DO UPDATE SET is_ad = excluded.is_ad,
                     count = count + excluded.count, day = excluded.day",
            )?;
            for (host, site) in sites {
                days.execute(params![host, day, site.ads as i64, site.trackers as i64, site.upgrades as i64])?;
                for (name, (is_ad, count)) in &site.blocked {
                    blocked.execute(params![host, name, is_ad, *count as i64, day])?;
                }
            }
        }
        change.commit()
    }

    /// The local day of a time, such as 20261230.
    fn day_of(&self, time: i64) -> Result<i64> {
        self.conn.prepare_cached(&format!("SELECT {DAY_OF}"))?.query_row([time], |row| row.get(0))
    }

    /// The last `days` days of all websites together.
    pub fn privacy_report(&self, days: i64, now: i64) -> Result<PrivacyReport> {
        let from = self.day_of(now - (days - 1) * DAY)?;
        Ok(PrivacyReport {
            days: self.count_days("day >= ?1 AND ?2 = ?2", from, "")?,
            sites: self
                .conn
                .prepare_cached(
                    "SELECT host, SUM(ads), SUM(trackers), SUM(upgrades) FROM site_days WHERE day >= ?1
                     GROUP BY host ORDER BY SUM(ads) + SUM(trackers) DESC, host LIMIT ?2",
                )?
                .query_map([from, MOST_SITES], |row| {
                    Ok(SiteTotal {
                        host: row.get(0)?,
                        ads: row.get::<_, i64>(1)? as u64,
                        trackers: row.get::<_, i64>(2)? as u64,
                        upgrades: row.get::<_, i64>(3)? as u64,
                    })
                })?
                .collect::<Result<_>>()?,
            blocked: self.list_blocked(
                "SELECT blocked, MAX(is_ad), SUM(count), COUNT(*) FROM site_blocked WHERE day >= ?1 AND ?2 = ?2
                 GROUP BY blocked ORDER BY COUNT(*) DESC, SUM(count) DESC, blocked LIMIT ?3",
                from,
                "",
            )?,
        })
    }

    /// Everything known about one website.
    pub fn site_report(&self, host: &str) -> Result<SiteReport> {
        Ok(SiteReport {
            days: self.count_days("day >= ?1 AND host = ?2", 0, host)?,
            blocked: self.list_blocked(
                "SELECT b.blocked, b.is_ad, b.count,
                     (SELECT COUNT(*) FROM site_blocked o WHERE o.blocked = b.blocked)
                 FROM site_blocked b WHERE b.day >= ?1 AND b.host = ?2
                 ORDER BY b.count DESC, b.blocked LIMIT ?3",
                0,
                host,
            )?,
        })
    }

    fn count_days(&self, which: &str, from: i64, host: &str) -> Result<Vec<DayCount>> {
        self.conn
            .prepare_cached(&format!(
                "SELECT day, SUM(ads), SUM(trackers), SUM(upgrades) FROM site_days WHERE {which}
                 GROUP BY day ORDER BY day"
            ))?
            .query_map(params![from, host], |row| {
                Ok(DayCount {
                    day: row.get(0)?,
                    ads: row.get::<_, i64>(1)? as u64,
                    trackers: row.get::<_, i64>(2)? as u64,
                    upgrades: row.get::<_, i64>(3)? as u64,
                })
            })?
            .collect()
    }

    fn list_blocked(&self, query: &str, from: i64, host: &str) -> Result<Vec<BlockedTotal>> {
        self.conn
            .prepare_cached(query)?
            .query_map(params![from, host, MOST_BLOCKED], |row| {
                Ok(BlockedTotal {
                    host: row.get(0)?,
                    is_ad: row.get(1)?,
                    count: row.get::<_, i64>(2)? as u64,
                    sites: row.get(3)?,
                })
            })?
            .collect()
    }

    /// Delete the days from `since` on, or everything.
    pub fn forget_reports(&self, since: Option<i64>) -> Result<()> {
        let from = since.map_or(Ok(0), |since| self.day_of(since))?;
        self.conn.execute("DELETE FROM site_days WHERE day >= ?1", [from])?;
        self.conn.execute("DELETE FROM site_blocked WHERE day >= ?1", [from]).map(drop)
    }

    pub fn forget_report_of(&self, host: &str) -> Result<()> {
        self.conn.execute("DELETE FROM site_days WHERE host = ?1", [host])?;
        self.conn.execute("DELETE FROM site_blocked WHERE host = ?1", [host]).map(drop)
    }

    /// Drop what is too old.
    pub fn tidy_reports(&self, now: i64) -> Result<()> {
        let until = self.day_of(now - KEPT_DAYS * DAY)?;
        self.conn.execute("DELETE FROM site_days WHERE day < ?1", [until])?;
        self.conn.execute("DELETE FROM site_blocked WHERE day < ?1", [until]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: i64 = 1_798_632_000;

    fn count(ads: u64, trackers: u64, blocked: &[(&str, bool, u64)]) -> SiteCount {
        let blocked = blocked.iter().map(|(host, is_ad, n)| (host.to_string(), (*is_ad, *n))).collect();
        SiteCount { ads, trackers, upgrades: 1, blocked }
    }

    #[test]
    fn reports_add_up_and_go_with_the_history() {
        let db = Storage::open_in_memory().unwrap();
        let news = || ("news.example".to_string(), count(2, 1, &[("ads.example", true, 2), ("spy.example", false, 1)]));
        let shop = || ("shop.example".to_string(), count(0, 4, &[("spy.example", false, 4)]));
        db.add_to_reports(&HashMap::from([news()]), NOON - 40 * DAY).unwrap();
        db.add_to_reports(&HashMap::from([news()]), NOON - DAY).unwrap();
        db.add_to_reports(&HashMap::from([news(), shop()]), NOON).unwrap();
        db.add_to_reports(&HashMap::from([shop()]), NOON).unwrap();

        let week = db.privacy_report(7, NOON).unwrap();
        assert_eq!(week.days.iter().map(|d| (d.ads, d.trackers)).collect::<Vec<_>>(), [(2, 1), (2, 9)]);
        assert_eq!(week.sites.iter().map(|s| (s.host.as_str(), s.trackers)).collect::<Vec<_>>(), [("shop.example", 8), ("news.example", 2)]);
        assert_eq!((week.blocked[0].host.as_str(), week.blocked[0].sites, week.blocked[0].is_ad), ("spy.example", 2, false));

        let site = db.site_report("news.example").unwrap();
        assert_eq!(site.days.len(), 3);
        assert_eq!((site.blocked[0].host.as_str(), site.blocked[0].count, site.blocked[1].sites), ("ads.example", 6, 2));

        db.forget_reports(Some(NOON)).unwrap();
        assert_eq!(db.privacy_report(7, NOON).unwrap().days.len(), 1);
        db.tidy_reports(NOON + 60 * DAY).unwrap();
        assert_eq!(db.site_report("news.example").unwrap().days.len(), 1);
        db.forget_report_of("news.example").unwrap();
        assert!(db.site_report("news.example").unwrap().days.is_empty());
        db.forget_reports(None).unwrap();
        assert_eq!(db.privacy_report(90, NOON).unwrap(), PrivacyReport::default());
    }
}
