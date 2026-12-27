//! How the lists of Bruma say when something was.

use std::time::{Duration, SystemTime};

use objc2::rc::Retained;
use objc2_foundation::*;

use bruma_core::language::Language;

pub struct Dates {
    calendar: Retained<NSCalendar>,
    day: Retained<NSDateFormatter>,
    day_of_a_year: Retained<NSDateFormatter>,
    time: Retained<NSDateFormatter>,
}

/// Whether this Mac writes 5:20 and not 17:20.
pub fn has_twelve_hours() -> bool {
    let locale = NSLocale::currentLocale();
    let format =
        NSDateFormatter::dateFormatFromTemplate_options_locale(ns_string!("j"), 0, Some(&locale));
    format.is_some_and(|format| format.to_string().contains('a'))
}

impl Dates {
    pub fn new() -> Self {
        let formatter = |format: &str| {
            let formatter = NSDateFormatter::new();
            let code = NSString::from_str(Language::current().code());
            formatter.setLocale(Some(&NSLocale::localeWithLocaleIdentifier(&code)));
            formatter.setDateFormat(Some(&NSString::from_str(format)));
            formatter
        };
        Self {
            calendar: NSCalendar::currentCalendar(),
            day: formatter(&t!("dates.day")),
            day_of_a_year: formatter(&t!("dates.day_of_a_year")),
            time: formatter(if has_twelve_hours() { "h:mm a" } else { "H:mm" }),
        }
    }

    /// Of `time`, which is in milliseconds since 1970 as all the others.
    pub fn start_of_day(&self, time: i64) -> i64 {
        let start = self.calendar.startOfDayForDate(&date(time));
        (start.timeIntervalSince1970() * 1000.0) as i64
    }

    /// The name of its day, to go over a part of a list.
    pub fn day(&self, time: i64) -> String {
        let date = date(time);
        if self.calendar.isDateInToday(&date) {
            return t!("dates.today").into();
        }
        if self.calendar.isDateInYesterday(&date) {
            return t!("dates.yesterday").into();
        }
        let year = NSCalendarUnit::Year;
        let this_year =
            self.calendar
                .isDate_equalToDate_toUnitGranularity(&date, &NSDate::now(), year);
        let format = if this_year {
            &self.day
        } else {
            &self.day_of_a_year
        };
        // Spanish writes the days in lower case, and here they start a line.
        capital(&format.stringFromDate(&date).to_string())
    }

    pub fn time(&self, time: i64) -> String {
        self.time.stringFromDate(&date(time)).to_string()
    }
}

/// How long ago `time` was, as the end of a sentence.
pub fn ago(time: SystemTime) -> String {
    // The clock may have gone back meanwhile.
    let gone = time.elapsed().unwrap_or_default();
    if gone < Duration::from_secs(60) {
        return t!("dates.just_now").into();
    }
    let formatter = NSRelativeDateTimeFormatter::new();
    let code = NSString::from_str(Language::current().code());
    formatter.setLocale(Some(&NSLocale::localeWithLocaleIdentifier(&code)));
    formatter.setUnitsStyle(NSRelativeDateTimeFormatterUnitsStyle::Full);
    let text = formatter.localizedStringFromTimeInterval(-gone.as_secs_f64());
    text.to_string()
}

fn date(time: i64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(time as f64 / 1000.0)
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.collect::<String>() + letters.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_long_ago_in_the_language_of_bruma() {
        let ago = |seconds| ago(SystemTime::now() - Duration::from_secs(seconds));
        assert_eq!(ago(59), "hace un momento");
        assert_eq!(ago(60), "hace 1 minuto");
        assert_eq!(ago(2 * 60 * 60), "hace 2 horas");
        assert_eq!(ago(3 * 24 * 60 * 60), "hace 3 días");
        let later = SystemTime::now() + Duration::from_secs(600);
        assert_eq!(super::ago(later), "hace un momento");
    }

    #[test]
    fn a_day_starts_with_a_capital() {
        assert_eq!(capital("miércoles 2 de abril"), "Miércoles 2 de abril");
        assert_eq!(capital(""), "");
    }
}
