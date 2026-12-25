//! What the new tab says about the time.

const DAYS: [&str; 7] = [
    "domingo",
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
];
const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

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
        let name = |names: &[&'static str], number: usize| {
            let index = number.checked_sub(1);
            index.and_then(|index| names.get(index).copied())
        };
        let day = name(&DAYS, self.weekday).unwrap_or_default();
        let month = name(&MONTHS, self.month).unwrap_or_default();
        let mut letters = day.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        let day: String = first.chain(letters).collect();
        format!("{day}, {} de {month}", self.day)
    }

    pub fn greeting(&self) -> &'static str {
        match self.hour {
            5..12 => "Buenos días",
            12..20 => "Buenas tardes",
            _ => "Buenas noches",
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
