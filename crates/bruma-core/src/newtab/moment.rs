//! What the new tab says about the time.

use std::borrow::Cow;

use rust_i18n::t;

/// The texts with the names of the days.
const DAYS: [&str; 7] = [
    "calendar.weekday.sunday",
    "calendar.weekday.monday",
    "calendar.weekday.tuesday",
    "calendar.weekday.wednesday",
    "calendar.weekday.thursday",
    "calendar.weekday.friday",
    "calendar.weekday.saturday",
];
const MONTHS: [&str; 12] = [
    "calendar.month.january",
    "calendar.month.february",
    "calendar.month.march",
    "calendar.month.april",
    "calendar.month.may",
    "calendar.month.june",
    "calendar.month.july",
    "calendar.month.august",
    "calendar.month.september",
    "calendar.month.october",
    "calendar.month.november",
    "calendar.month.december",
];

/// Of the one with this number, where January is 1.
pub fn month_name(month: usize) -> Cow<'static, str> {
    name(&MONTHS, month)
}

fn name(names: &[&'static str], number: usize) -> Cow<'static, str> {
    let index = number.checked_sub(1);
    let name = index.and_then(|index| names.get(index));
    name.map_or(Cow::Borrowed(""), |name| t!(*name))
}

/// A time where the person is. The weekday starts with 1 for Sunday, as in a calendar of macOS, and the month with 1 too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub hour: usize,
    pub minute: usize,
    pub second: usize,
    pub weekday: usize,
    pub day: usize,
    pub month: usize,
}

impl Moment {
    /// Without "a. m." or "p. m.", as the clock of a locked Mac.
    pub fn hour(&self, has_twelve: bool) -> String {
        let hour = match self.hour {
            hour if !has_twelve => hour,
            0 | 12 => 12,
            hour => hour % 12,
        };
        format!("{hour}:{:02}", self.minute)
    }

    pub fn date(&self) -> String {
        let day = name(&DAYS, self.weekday);
        // Spanish writes it in lower case, and here it starts a line.
        let mut letters = day.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        let day: String = first.chain(letters).collect();
        let month = month_name(self.month);
        t!("calendar.day", weekday = day, day = self.day, month = month).into()
    }

    pub fn greeting(&self) -> Cow<'static, str> {
        match self.hour {
            5..12 => t!("newtab.greeting.morning"),
            12..20 => t!("newtab.greeting.afternoon"),
            _ => t!("newtab.greeting.night"),
        }
    }

    pub fn seconds_to_next_minute(&self) -> usize {
        60 - self.second.min(59)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: usize, minute: usize) -> Moment {
        Moment {
            hour,
            minute,
            second: 0,
            weekday: 6,
            day: 25,
            month: 12,
        }
    }

    #[test]
    fn the_hour_follows_what_the_person_has() {
        for (moment, whole, half) in [
            (at(0, 5), "0:05", "12:05"),
            (at(9, 30), "9:30", "9:30"),
            (at(12, 0), "12:00", "12:00"),
            (at(17, 20), "17:20", "5:20"),
        ] {
            assert_eq!(
                (moment.hour(false), moment.hour(true)),
                (whole.into(), half.into())
            );
        }
    }

    #[test]
    fn says_the_day_and_greets_by_its_part() {
        assert_eq!(at(0, 0).date(), "Viernes, 25 de diciembre");
        for (hour, greeting) in [
            (4, "Buenas noches"),
            (5, "Buenos días"),
            (12, "Buenas tardes"),
            (20, "Buenas noches"),
        ] {
            assert_eq!(at(hour, 0).greeting(), greeting, "{hour}");
        }
    }

    #[test]
    fn the_next_minute_is_never_now() {
        let moment = |second| Moment { second, ..at(1, 1) };
        for (second, left) in [(0, 60), (59, 1), (60, 1)] {
            assert_eq!(moment(second).seconds_to_next_minute(), left);
        }
    }
}
