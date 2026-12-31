//! Which saved passwords should be changed: weak ones, the same one in several places, and
//! those that are known from a leak.

use std::collections::HashMap;
use std::time::Duration;

use crate::net;
use crate::types::PasswordCheckup;
use crate::webview::{sha1, sha256};

/// Answers with everything that begins with the five characters it is told, so it never
/// learns which password was meant. See haveibeenpwned.com/API/v3#PwnedPasswords.
const LEAKS_URL: &str = "https://api.pwnedpasswords.com/range/";
const MOST_BYTES: u64 = 4 * 1024 * 1024;

/// A saved password, as far as looking at it needs: nothing here can be turned back.
pub struct Looked {
    pub id: i64,
    /// The site, so that one login for two hosts of it does not count as used twice.
    pub site: String,
    strength: u8,
    same: [u8; 32],
    leak: [u8; 20],
}

impl Looked {
    pub fn at(id: i64, site: String, password: &str) -> Self {
        let bytes = password.as_bytes();
        Self { id, site, strength: super::strength(password), same: sha256(bytes), leak: sha1(bytes) }
    }
}

pub fn look(all: &[Looked]) -> PasswordCheckup {
    let mut by_password: HashMap<[u8; 32], Vec<&Looked>> = HashMap::new();
    for one in all {
        by_password.entry(one.same).or_default().push(one);
    }
    let mut reused: Vec<Vec<i64>> = by_password
        .into_values()
        .filter(|group| group.iter().any(|one| one.site != group[0].site))
        .map(|group| group.iter().map(|one| one.id).collect())
        .collect();
    reused.sort_by_key(|group| (std::cmp::Reverse(group.len()), group[0]));
    PasswordCheckup {
        weak: all.iter().filter(|one| one.strength <= 1).map(|one| one.id).collect(),
        reused,
        leaked: None,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// Whether the rest of a hash is in what the service answered. A count of 0 is padding.
fn is_listed(answer: &str, rest: &str) -> bool {
    answer.lines().filter_map(|line| line.trim().split_once(':')).any(|(known, count)| known.eq_ignore_ascii_case(rest) && count != "0")
}

/// Ask for every password. Slow, so not for the thread that draws.
pub fn leaked(all: &[Looked]) -> Result<Vec<i64>, String> {
    leaked_with(all, |start| {
        let bytes = net::get(&format!("{LEAKS_URL}{start}"), MOST_BYTES, Duration::from_secs(15))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    })
}

fn leaked_with(all: &[Looked], ask: impl Fn(&str) -> Result<String, String> + Sync) -> Result<Vec<i64>, String> {
    let mut by_start: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    for one in all {
        let hash = hex(&one.leak);
        by_start.entry(hash[..5].to_string()).or_default().push((one.id, hash[5..].to_string()));
    }
    let starts: Vec<_> = by_start.into_iter().collect();
    // A few at a time: hundreds of passwords should not take minutes.
    let parts = starts.chunks(starts.len().div_ceil(6).max(1));
    let mut found = std::thread::scope(|scope| {
        let ask = &ask;
        let running: Vec<_> = parts
            .map(|part| {
                scope.spawn(move || {
                    let mut found = Vec::new();
                    for (start, wanted) in part {
                        let answer = ask(start)?;
                        found.extend(wanted.iter().filter(|(_, rest)| is_listed(&answer, rest)).map(|(id, _)| *id));
                    }
                    Ok::<_, String>(found)
                })
            })
            .collect();
        running.into_iter().map(|one| one.join().map_err(|_| "The check stopped".to_string())?).collect::<Result<Vec<_>, _>>()
    })?
    .concat();
    found.sort_unstable();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: i64, site: &str, password: &str) -> Looked {
        Looked::at(id, site.into(), password)
    }

    #[test]
    fn finds_weak_and_repeated_ones() {
        let all = [
            at(1, "a.com", "vT7qLz!m4KpR2wXe"),
            at(2, "b.com", "vT7qLz!m4KpR2wXe"),
            at(3, "c.com", "password"),
            // Two hosts of one site, and one login there.
            at(4, "d.com", "nR8!xQw2#Lm5vBz9"),
            at(5, "d.com", "nR8!xQw2#Lm5vBz9"),
        ];
        let found = look(&all);
        assert_eq!(found.weak, [3]);
        assert_eq!(found.reused, [vec![1, 2]]);
        assert_eq!(found.leaked, None);
    }

    #[test]
    fn only_the_start_of_a_hash_is_told() {
        let all = [at(1, "a.com", "password"), at(2, "b.com", "nR8!xQw2#Lm5vBz9"), at(3, "c.com", "password")];
        let asked = std::sync::Mutex::new(Vec::new());
        let found = leaked_with(&all, |start| {
            asked.lock().unwrap().push(start.to_string());
            // SHA-1 of "password" is 5BAA61E4C9B93F3F0682250B6CF8331B7EE68FD8.
            Ok("1E4C9B93F3F0682250B6CF8331B7EE68FD8:9545824\r\n0018A45C4D1DEF81644B54AB7F969B88D65:0".into())
        });
        assert_eq!(found.unwrap(), [1, 3]);
        let asked = asked.into_inner().unwrap();
        assert_eq!(asked.len(), 2);
        assert!(asked.contains(&"5BAA6".to_string()) && asked.iter().all(|a| a.len() == 5));
        assert!(leaked_with(&all, |_| Err("offline".into())).is_err());
        assert!(!is_listed("ABC:0", "ABC"));
    }
}
