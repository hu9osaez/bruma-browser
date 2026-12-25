//! The weather of a place: what to ask Open-Meteo and what its answers say. Without a key, for a use that is not commercial.

use std::borrow::Cow;

use rust_i18n::t;
use serde_json::Value;

use crate::address::percent_encode;
use crate::language::Language;
use crate::settings::City;

/// Where the data comes from, which its license (CC BY 4.0) asks to say.
pub const SOURCE: &str = "https://open-meteo.com/";
/// An answer changes every 15 minutes, and nobody dresses twice in half an hour.
pub const FRESH: i64 = 30 * 60 * 1000;
/// How long to wait after a question without an answer.
pub const RETRY: i64 = 60 * 1000;
const PLACES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    /// In degrees Celsius, as the ones below.
    pub now: i64,
    pub most: i64,
    pub least: i64,
    /// Of the World Meteorological Organization.
    code: u64,
    is_day: bool,
}

/// A city that has the name that a person wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub city: City,
    /// With what tells it apart from the others with that name.
    pub whole: String,
}

impl City {
    /// Only knows where it is with one decimal, some 11 km, which is enough for the weather and says less of the person.
    pub fn near(name: &str, latitude: f64, longitude: f64) -> Self {
        let near = |degrees: f64| (degrees * 10.0).round() / 10.0;
        Self {
            name: name.into(),
            latitude: near(latitude),
            longitude: near(longitude),
        }
    }
}

pub fn address(city: &City) -> String {
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.1}&longitude={:.1}&current=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min&forecast_days=1&timezone=auto",
        city.latitude, city.longitude
    )
}

pub fn address_of_places(name: &str) -> String {
    format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count={PLACES}&language={}&format=json",
        percent_encode(name),
        Language::now().code()
    )
}

/// `None` for an answer without the weather.
pub fn read(answer: &[u8]) -> Option<Weather> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let (now, day) = (&answer["current"], &answer["daily"]);
    let degrees = |value: &Value| Some(value.as_f64()?.round() as i64);
    Some(Weather {
        now: degrees(&now["temperature_2m"])?,
        most: degrees(&day["temperature_2m_max"][0])?,
        least: degrees(&day["temperature_2m_min"][0])?,
        code: now["weather_code"].as_u64()?,
        is_day: now["is_day"].as_u64() != Some(0),
    })
}

/// `None` for an answer that makes no sense. Without any city it has no list.
pub fn read_places(answer: &[u8]) -> Option<Vec<Found>> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let places = answer.as_object()?.get("results");
    let places = places.and_then(Value::as_array).into_iter().flatten();
    let found = places.filter_map(|place| {
        let name = place["name"].as_str()?;
        let (latitude, longitude) = (place["latitude"].as_f64()?, place["longitude"].as_f64()?);
        let mut whole = vec![name];
        for part in [&place["admin1"], &place["country"]] {
            whole.extend(part.as_str().filter(|part| !whole.contains(part)));
        }
        Some(Found {
            city: City::near(name, latitude, longitude),
            whole: whole.join(", "),
        })
    });
    Some(found.take(PLACES).collect())
}

impl Weather {
    /// Of the drawings of the system.
    pub fn symbol(&self) -> &'static str {
        match (self.code, self.is_day) {
            (0 | 1, true) => "sun.max.fill",
            (0 | 1, false) => "moon.stars.fill",
            (2, true) => "cloud.sun.fill",
            (2, false) => "cloud.moon.fill",
            (45 | 48, _) => "cloud.fog.fill",
            (51..=57, _) => "cloud.drizzle.fill",
            (61..=67 | 80..=82, _) => "cloud.rain.fill",
            (71..=77 | 85 | 86, _) => "cloud.snow.fill",
            (95..=99, _) => "cloud.bolt.rain.fill",
            _ => "cloud.fill",
        }
    }

    pub fn words(&self) -> Cow<'static, str> {
        match self.code {
            0 => t!("weather.clear"),
            1 => t!("weather.mostly_clear"),
            2 => t!("weather.partly_cloudy"),
            3 => t!("weather.cloudy"),
            45 | 48 => t!("weather.fog"),
            51..=57 => t!("weather.drizzle"),
            61..=67 => t!("weather.rain"),
            71..=77 => t!("weather.snow"),
            80..=82 => t!("weather.showers"),
            85 | 86 => t!("weather.snow_showers"),
            95..=99 => t!("weather.storm"),
            _ => t!("weather.unknown"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &[u8] = br#"{"latitude":-33.356766,"longitude":-70.66666,"timezone":"America/Santiago","current":{"time":"2026-12-25T14:15","interval":900,"temperature_2m":23.1,"weather_code":1,"is_day":1},"daily":{"time":["2026-12-25"],"temperature_2m_max":[23.6],"temperature_2m_min":[-0.4]}}"#;

    #[test]
    fn says_no_more_than_it_needs_about_where_the_person_is() {
        let city = City::near("Santiago", -33.45694, -70.64827);
        assert_eq!((city.latitude, city.longitude), (-33.5, -70.6));
        assert!(address(&city).contains("?latitude=-33.5&longitude=-70.6&"));
    }

    #[test]
    fn reads_the_weather_in_whole_degrees() {
        let weather = read(ANSWER).unwrap();
        assert_eq!((weather.now, weather.most, weather.least), (23, 24, 0));
        assert_eq!(
            (weather.symbol(), &*weather.words()),
            ("sun.max.fill", "Casi despejado")
        );
        for bad in [&b"{"[..], b"{}", br#"{"reason":"no","error":true}"#] {
            assert_eq!(read(bad), None);
        }
    }

    #[test]
    fn finds_cities_and_tells_them_apart() {
        let answer = r#"{"results":[{"id":1,"name":"Valparaíso","latitude":-33.036,"longitude":-71.62963,"country":"Chile","admin1":"Región de Valparaíso"},{"name":"Roma","latitude":41.9,"longitude":12.5,"admin1":"Roma","country":"Italia"},{"name":"Nowhere"}]}"#;
        let found = read_places(answer.as_bytes()).unwrap();
        let names: Vec<_> = found.iter().map(|found| &*found.whole).collect();
        assert_eq!(
            names,
            ["Valparaíso, Región de Valparaíso, Chile", "Roma, Italia"]
        );
        assert_eq!(found[0].city, City::near("Valparaíso", -33.0, -71.6));
        assert_eq!(read_places(br#"{"generationtime_ms":0.5}"#), Some(vec![]));
        assert_eq!(read_places(b"no"), None);
        assert!(address_of_places("Viña & x").contains("?name=Vi%C3%B1a%20%26%20x&"));
    }
}
