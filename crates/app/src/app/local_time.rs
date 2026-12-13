//! Local wall-clock time, read in exactly one place.
//!
//! `GetLocalTime` was previously called from three sites, each repeating the `SYSTEMTIME` initialisation and its
//! SAFETY comment. The offset arithmetic differed slightly between them as well, which is the kind of drift that is
//! invisible until a DST boundary. One reader, one set of fields, and the callers just do calendar maths.
//!
//! Non-Windows platforms have no local timezone available here (no `tzdata` dependency), so [`local_wall`] returns
//! `None` and callers fall back to UTC — the same trade the previous per-site implementations made.

/// The local wall clock, as calendar fields.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LocalWall {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

impl LocalWall {
    /// Whether the date fields form a calendar date we can do arithmetic on.
    pub(crate) fn has_valid_date(&self) -> bool {
        self.year >= 1970 && (1..=12).contains(&self.month) && (1..=31).contains(&self.day)
    }
}

/// Read the local wall clock.
#[cfg(windows)]
pub(crate) fn local_wall() -> Option<LocalWall> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;

    let mut local = SYSTEMTIME::default();
    // SAFETY: `GetLocalTime` writes only this one struct.
    unsafe { GetLocalTime(&mut local) };
    Some(LocalWall {
        year: i64::from(local.wYear),
        month: i64::from(local.wMonth),
        day: i64::from(local.wDay),
        hour: i64::from(local.wHour),
        minute: i64::from(local.wMinute),
        second: i64::from(local.wSecond),
    })
}

/// Read the local wall clock (no local timezone without a `tzdata` dependency).
#[cfg(not(windows))]
pub(crate) fn local_wall() -> Option<LocalWall> {
    None
}

#[cfg(test)]
mod tests {
    use super::LocalWall;

    /// The date guard rejects the zeroed struct (no time available) and out-of-range months/days.
    #[test]
    fn local_wall_rejects_unusable_dates() {
        let wall = |year, month, day| LocalWall {
            year,
            month,
            day,
            hour: 0,
            minute: 0,
            second: 0,
        };
        assert!(
            !wall(0, 0, 0).has_valid_date(),
            "全零（无时间）应判为不可用"
        );
        assert!(!wall(1969, 12, 31).has_valid_date(), "1970 之前不可用");
        assert!(!wall(2026, 0, 1).has_valid_date(), "月份 0 不可用");
        assert!(!wall(2026, 13, 1).has_valid_date(), "月份 13 不可用");
        assert!(!wall(2026, 1, 0).has_valid_date(), "日期 0 不可用");
        assert!(!wall(2026, 1, 32).has_valid_date(), "日期 32 不可用");
        assert!(wall(2026, 12, 13).has_valid_date());
    }
}
