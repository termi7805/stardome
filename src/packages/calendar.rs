use std::time::{SystemTime, UNIX_EPOCH};

pub fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 86400
}

pub fn days(date: &str) -> Option<u64> {
    let mut parts = date.get(..10)?.splitn(3, '-').map(|part| part.parse::<u64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    if year < 1970 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let in_year = (153 * month + 2) / 5 + day - 1;
    Some(year * 365 + year / 4 - year / 100 + year / 400 + in_year - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dismissals::day;

    #[test]
    fn a_date_is_the_same_both_ways() {
        for since in [0, 1, 58, 59, 60, 789, 11_016, 19_782, 20_800, 40_000] {
            assert_eq!(days(&format!("{}T01:02:03Z", day(since))), Some(since));
        }
        for odd in ["", "2020", "2020-13-01", "1969-12-31", "2020-1-1", "éééééé", "aaaa-bb-cc"]
        {
            assert_eq!(days(odd), None, "{odd}");
        }
    }
}
