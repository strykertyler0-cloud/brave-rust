//! Optional weather on the new tab page, from open-meteo.com. It needs no account.
//! The user types a place; the browser never looks up where they are.

use std::time::Duration;

use serde::Deserialize;
use url::form_urlencoded::byte_serialize;

use crate::net;
use crate::types::{Weather, WeatherPlace};

const TIMEOUT: Duration = Duration::from_secs(12);
const MAX_ANSWER: u64 = 256 * 1024;

#[derive(Deserialize)]
struct Found {
    #[serde(default)]
    results: Vec<Place>,
}

#[derive(Deserialize)]
struct Place {
    name: String,
    latitude: f64,
    longitude: f64,
    admin1: Option<String>,
    country: Option<String>,
}

pub fn find_places(query: &str) -> Result<Vec<WeatherPlace>, String> {
    let name: String = byte_serialize(query.trim().as_bytes()).collect();
    let url =
        format!("https://geocoding-api.open-meteo.com/v1/search?count=6&format=json&name={name}");
    parse_places(&net::get(&url, MAX_ANSWER, TIMEOUT)?)
}

fn parse_places(raw: &[u8]) -> Result<Vec<WeatherPlace>, String> {
    let found: Found = serde_json::from_slice(raw).map_err(|_| unreadable())?;
    let label = |p: &Place| {
        let mut parts = vec![p.name.clone()];
        for part in [&p.admin1, &p.country].into_iter().flatten() {
            if !parts.contains(part) {
                parts.push(part.clone());
            }
        }
        parts.join(", ")
    };
    Ok(found
        .results
        .iter()
        .map(|p| WeatherPlace {
            name: label(p),
            latitude: p.latitude,
            longitude: p.longitude,
        })
        .collect())
}

#[derive(Deserialize)]
struct Forecast {
    current: Current,
    daily: Daily,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f32,
    apparent_temperature: f32,
    weather_code: u16,
    is_day: u8,
}

#[derive(Deserialize)]
struct Daily {
    time: Vec<String>,
    weather_code: Vec<u16>,
    temperature_2m_max: Vec<f32>,
    temperature_2m_min: Vec<f32>,
}

pub fn fetch(place: &WeatherPlace, unit: &str) -> Result<Weather, String> {
    // Two decimals are about a kilometre, which is all a forecast needs.
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.2}&longitude={:.2}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min\
         &forecast_days=5&timezone=auto&temperature_unit={unit}",
        place.latitude, place.longitude
    );
    parse_forecast(&net::get(&url, MAX_ANSWER, TIMEOUT)?, &place.name)
}

fn parse_forecast(raw: &[u8], place: &str) -> Result<Weather, String> {
    let Forecast { current, daily } = serde_json::from_slice(raw).map_err(|_| unreadable())?;
    let mut days: Vec<_> = daily
        .time
        .into_iter()
        .zip(daily.weather_code)
        .zip(daily.temperature_2m_max)
        .zip(daily.temperature_2m_min)
        .map(|(((date, code), high), low)| (date, code, high, low))
        .collect();
    if days.is_empty() {
        return Err(unreadable());
    }
    let (_, _, high, low) = days.remove(0);
    Ok(Weather {
        place: place.split(',').next().unwrap_or(place).to_string(),
        temperature: current.temperature_2m,
        feels_like: current.apparent_temperature,
        code: current.weather_code,
        is_day: current.is_day == 1,
        high,
        low,
        days,
    })
}

fn unreadable() -> String {
    "The weather service sent an unexpected answer".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_the_service_are_understood() {
        let places = parse_places(
            br#"{"results":[{"name":"Oslo","latitude":59.9,"longitude":10.7,"admin1":"Oslo","country":"Norway"}]}"#,
        )
        .unwrap();
        assert_eq!(places[0].name, "Oslo, Norway");
        assert!(parse_places(b"{}").unwrap().is_empty());

        let raw = br#"{"current":{"temperature_2m":-3.4,"apparent_temperature":-8,"weather_code":71,"is_day":0},
            "daily":{"time":["2026-12-30","2026-12-31"],"weather_code":[71,3],
            "temperature_2m_max":[-1,2.5],"temperature_2m_min":[-6,-2]}}"#;
        let w = parse_forecast(raw, "Oslo, Norway").unwrap();
        assert_eq!((w.place.as_str(), w.code, w.is_day), ("Oslo", 71, false));
        assert_eq!((w.high, w.low, w.days.len()), (-1.0, -6.0, 1));
        assert!(parse_forecast(b"[]", "x").is_err());
    }
}
