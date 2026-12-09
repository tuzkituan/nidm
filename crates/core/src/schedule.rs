use chrono::NaiveTime;

/// Whether `now` falls in the daily window `[start, stop)`. A window whose
/// stop is earlier than its start runs past midnight.
pub fn in_window(now: NaiveTime, start: NaiveTime, stop: NaiveTime) -> bool {
    if start <= stop {
        start <= now && now < stop
    } else {
        now >= start || now < stop
    }
}

pub fn parse_time(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveTime {
        parse_time(s).unwrap()
    }

    #[test]
    fn same_day_window() {
        assert!(in_window(t("09:00"), t("09:00"), t("17:00")));
        assert!(in_window(t("12:30"), t("09:00"), t("17:00")));
        assert!(!in_window(t("17:00"), t("09:00"), t("17:00")));
        assert!(!in_window(t("08:59"), t("09:00"), t("17:00")));
    }

    #[test]
    fn overnight_window() {
        assert!(in_window(t("23:30"), t("23:00"), t("06:00")));
        assert!(in_window(t("02:00"), t("23:00"), t("06:00")));
        assert!(!in_window(t("06:00"), t("23:00"), t("06:00")));
        assert!(!in_window(t("12:00"), t("23:00"), t("06:00")));
    }

    #[test]
    fn rejects_bad_times() {
        assert!(parse_time("25:00").is_none());
        assert!(parse_time("9am").is_none());
    }
}
