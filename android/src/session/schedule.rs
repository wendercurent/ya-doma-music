//! Ограничение запросов продления при одновременных отказах плеера и страниц.
const DAY: u64 = 86400;

#[derive(Default)]
pub(crate) struct Schedule {
    busy: bool,
    pending: bool,
    retry_after: u64,
    check_after: u64,
}

impl Schedule {
    pub(crate) fn begin(&mut self, now: u64, expires: Option<u64>, page_401: bool, player_401: bool) -> bool {
        if self.busy {
            return false;
        }
        // У страницы отказ приходит один раз. У плеера это состояние, которое
        // ещё может быть старым, пока он обрабатывает команду смены токена.
        self.pending |= page_401;
        let due = now >= self.check_after && expires.is_some_and(|t| t <= now.saturating_add(30 * DAY));
        if now < self.retry_after || !(self.pending || player_401 || due) {
            return false;
        }
        self.busy = true;
        true
    }

    pub(crate) fn finish(&mut self, now: u64, retry: bool) {
        self.busy = false;
        self.retry_after = now.saturating_add(60);
        if !retry {
            self.pending = false;
            self.check_after = now.saturating_add(DAY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renew_before_expiry_at_most_once_a_day() {
        let mut s = Schedule::default();
        let end = Some(31 * DAY);
        assert!(!s.begin(0, end, false, false));
        assert!(s.begin(DAY, end, false, false));
        assert!(!s.begin(DAY + 1, end, true, true));
        s.finish(DAY + 2, false);
        assert!(!s.begin(DAY + 70, end, false, false));
        assert!(s.begin(2 * DAY + 2, end, false, false));
    }

    #[test]
    fn retry_one_shot_failure_after_network_outage() {
        let mut s = Schedule::default();
        assert!(!s.begin(0, None, false, false));
        assert!(s.begin(1, None, true, false));
        s.finish(2, true);
        assert!(!s.begin(61, None, false, false));
        assert!(s.begin(62, None, false, false));
        s.finish(63, false);
        assert!(!s.begin(64, None, false, true));
        assert!(!s.begin(123, None, false, false));
    }

    #[test]
    fn remember_new_page_failure_while_waiting() {
        let mut s = Schedule::default();
        assert!(s.begin(0, None, false, true));
        s.finish(1, false);
        assert!(!s.begin(2, None, true, false));
        assert!(s.begin(61, None, false, false));
    }
}
