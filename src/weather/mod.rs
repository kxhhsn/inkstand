//! Current conditions and the coming days, from any of several services.

pub mod places;
pub mod services;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use log::info;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::config::Config;
use crate::http::{self, Http, HttpError};
use crate::render::scene::{self, Sky};
use crate::sources::{Kind, Sources};
use crate::util::unix_now;
use places::Places;

const QUERY: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
const PATIENCE: Duration = Duration::from_secs(9);
const LIMIT: usize = 1024 * 1024;
/// Days that are fetched, today included.
pub const DAYS: usize = 10;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    /// Name of the service it comes from.
    pub source: &'static str,
    pub city: String,
    pub region: String,
    pub country: String,
    pub timezone: String,
    pub updated_at: String,
    pub observed_at: i64,
    pub condition: &'static str,
    pub is_day: bool,
    pub temp_c: f64,
    pub feelslike_c: f64,
    pub humidity_pct: f64,
    pub wind_kph: f64,
    pub sky: Sky,
    pub days: Vec<Day>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Day {
    /// `2026-12-24` where the place is.
    pub date: String,
    pub condition: &'static str,
    pub sky: Sky,
    pub high: Option<f64>,
    pub low: Option<f64>,
    /// Chance of rain or snow in percent.
    pub rain: Option<f64>,
}

/// What the dashboard knows about one city.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub data: Option<Report>,
    pub error: String,
    pub loading: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeatherError(pub String);

fn fail<T>(message: &str) -> Result<T, WeatherError> {
    Err(WeatherError(message.into()))
}

/// Free services answer one address only a few requests at a time, so they go
/// out one after another, and a refused one is repeated once.
async fn get(http: &Http, url: &str, header: Option<(&str, &str)>) -> Result<(u16, Value), WeatherError> {
    static TURN: Semaphore = Semaphore::const_new(2);
    let mut last = "无法连接天气服务，请检查网络。";
    for pause in [0, 1500] {
        tokio::time::sleep(Duration::from_millis(pause)).await;
        let _turn = TURN.acquire().await;
        let mut request = http.web().get(url).header("Accept", "application/json").timeout(PATIENCE);
        if let Some((name, value)) = header {
            request = request.header(name, value);
        }
        match http::json(request, LIMIT).await {
            Ok((429, _)) => last = "天气服务现在太忙，稍后会自动再试。",
            Ok(answer) => return Ok(answer),
            Err(HttpError::Failed) => {}
            Err(_) => return fail("天气服务返回了无法解析的数据。"),
        }
    }
    fail(last)
}

/// Fetch the weather now; temperatures in °C and wind in km/h. The services
/// are asked one after another until one of them knows.
pub async fn fetch(
    http: &Http, places: &Places, sources: &Sources, config: &Config, city: &str,
) -> Result<Report, WeatherError> {
    let place = places.find(http, city.trim()).await?;
    let mut first = None;
    for source in sources.order(Kind::Weather, config) {
        let started = Instant::now();
        let answer = services::ask(http, source, &sources.access(source.id), &place).await;
        let problem = answer.as_ref().err().map_or("", |e| e.0.as_str());
        sources.note(Kind::Weather, source.id, started, problem);
        match answer {
            Ok(report) => return Ok(report),
            Err(e) => {
                info!("{}：{}", source.name, e.0);
                first.get_or_insert(e);
            }
        }
    }
    Err(first.unwrap_or_else(|| WeatherError("没有可以使用的天气服务。".into())))
}

impl Report {
    /// Day of the week where the place is; 0 is Monday.
    pub fn weekday(&self) -> usize {
        self.coming().first().and_then(|d| weekday(&d.date)).unwrap_or(0)
    }

    /// Recent enough to answer a question with.
    pub fn is_fresh(&self) -> bool {
        unix_now() - (self.observed_at as f64) < 1800.0
    }

    /// The days from today on. Yesterday's forecast may still be here when the
    /// connection was lost before midnight.
    pub fn coming(&self) -> &[Day] {
        let zone = TimeZone::get(&self.timezone).unwrap_or(TimeZone::UTC);
        let today = jiff::Timestamp::now().to_zoned_datetime(zone).strftime("%Y-%m-%d").to_string();
        let past = self.days.iter().take_while(|d| d.date < today).count();
        &self.days[past..]
    }
}

/// The weather page for one of the cities.
pub fn scene(cities: &[String], index: usize, known: &HashMap<String, Entry>) -> scene::Weather {
    let entry = known.get(&cities[index]).cloned().unwrap_or_default();
    let data = entry.data.as_ref();
    let clock = data.and_then(|d| d.updated_at.split_whitespace().last()).unwrap_or("");
    let old = !entry.error.is_empty() || data.is_some_and(|d| unix_now() - d.observed_at as f64 > 1800.0);
    let status = match clock {
        "" if entry.loading => "正在获取".to_string(),
        "" => "暂无天气数据".to_string(),
        _ if old => format!("上次更新 {clock}"),
        _ => format!("{clock} 更新"),
    };
    let mut days = coming(data);
    let today = (!days.is_empty()).then(|| days.remove(0));
    scene::Weather {
        city: cities[index].clone(),
        beside: scene::beside(cities, index),
        status,
        temp: data.map(|d| d.temp_c),
        high: today.as_ref().and_then(|d| d.high),
        low: today.as_ref().and_then(|d| d.low),
        label: match data {
            Some(d) => d.condition.to_string(),
            None if entry.loading => "正在获取天气".into(),
            None => "暂无天气".into(),
        },
        sky: data.map_or(Sky::Unknown, |d| d.sky),
        night: data.is_some_and(|d| !d.is_day),
        feels: data.map(|d| d.feelslike_c),
        humidity: data.map(|d| d.humidity_pct),
        wind: data.map(|d| d.wind_kph),
        rain: today.as_ref().and_then(|d| d.rain),
        coming: days,
    }
}

/// The page with the coming days.
pub fn forecast(cities: &[String], index: usize, known: &HashMap<String, Entry>) -> scene::Forecast {
    let data = known.get(&cities[index]).and_then(|e| e.data.as_ref());
    scene::Forecast { city: cities[index].clone(), beside: scene::beside(cities, index), days: coming(data) }
}

/// Today and the next four days.
fn coming(data: Option<&Report>) -> Vec<scene::ForecastDay> {
    let days = data.map(Report::coming).unwrap_or_default().iter().take(5).enumerate();
    let day = |(i, day): (usize, &Day)| scene::ForecastDay {
        name: day_name(i, &day.date),
        date: day.date.get(5..).unwrap_or("").replace('-', "/"),
        label: day.condition.to_string(),
        sky: day.sky,
        high: day.high,
        low: day.low,
        rain: day.rain,
    };
    days.map(day).collect()
}

fn weekday(date: &str) -> Option<usize> {
    date.parse::<Date>().ok().map(|d| d.weekday().to_monday_zero_offset() as usize)
}

/// 今天, 明天, 后天, and then the day of the week.
fn day_name(index: usize, date: &str) -> String {
    match (index, weekday(date)) {
        (0, _) => "今天".into(),
        (1, _) => "明天".into(),
        (2, _) => "后天".into(),
        (_, Some(day)) => format!("周{}", ['一', '二', '三', '四', '五', '六', '日'][day]),
        _ => date.to_string(),
    }
}

/// What a model gets to know of the weather. `city` is the user's name for it.
pub fn for_model(report: &Report, city: &str) -> Value {
    let day = |(i, day): (usize, &Day)| {
        let date = day.date.parse::<Date>().map_or(day.date.clone(), |d| format!("{}月{}日", d.month(), d.day()));
        let names = ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"];
        let near = ["今天", "明天", "后天"].get(i).copied().unwrap_or("");
        let mut text =
            vec![date, weekday(&day.date).map_or("", |d| names[d]).into(), near.into(), day.condition.into()];
        text.extend(
            day.low.zip(day.high).map(|(low, high)| format!("{}到{}度", low.round() as i64, high.round() as i64)),
        );
        text.extend(day.rain.map(|rain| format!("降水概率{rain:.0}%")));
        text.retain(|part| !part.is_empty());
        text.join(" ")
    };
    let place = [report.country.as_str(), &report.region, &report.city].join(" ");
    json!({
        "city": city, "place": place.trim(), "updated_at": report.updated_at,
        "now": {"text": report.condition, "temperature": report.temp_c.round(), "feels_like": report.feelslike_c.round(),
            "humidity_percent": report.humidity_pct.round(), "wind_kph": report.wind_kph.round()},
        "days": report.coming().iter().enumerate().map(day).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::places::Place;
    use super::*;

    fn report(start: Date) -> Report {
        let zone = TimeZone::get("Asia/Shanghai").unwrap();
        let day = |i: i32| {
            start.checked_add(jiff::Span::new().days(i)).unwrap().to_zoned_datetime(zone.clone()).unwrap().timestamp()
        };
        let times: Vec<i64> = (0..DAYS as i32).map(|i| day(i).as_second()).collect();
        let payload = json!({"timezone": "Asia/Shanghai",
            "current": {"time": times[0] + 17 * 3600, "temperature_2m": 8.4, "relative_humidity_2m": 61, "is_day": 0,
                        "apparent_temperature": 5.9, "weather_code": 61, "wind_speed_10m": 11.2},
            "daily": {"time": times, "weather_code": [61, 3, 0, 0, 0, 0, 0, 0, 0, 0],
                "temperature_2m_max": [10.2, 8, 6, 5, 5, 5, 5, 5, 5, 5], "temperature_2m_min": [4.0, -2, 6, 1, 1, 1, 1, 1, 1, 1],
                "precipitation_probability_max": [90, 30, 5, 0, 0, 0, 0, 0, 0, 0]}});
        let place = Place::read(
            &json!({"name": "昆山", "region": "江苏省 苏州市", "country": "中国", "latitude": 31.4, "longitude": 121.0}),
        );
        services::open_meteo(&payload, &place.unwrap()).unwrap()
    }

    #[test]
    fn a_report_and_what_a_model_reads() {
        let today = jiff::Timestamp::now().to_zoned_datetime(TimeZone::get("Asia/Shanghai").unwrap()).date();
        let r = report(today);
        assert_eq!((r.condition, r.sky, r.is_day, r.days.len()), ("小雨", Sky::Rain, false, DAYS));
        assert!(r.updated_at.ends_with(" 17:00") && r.days[0].date == today.to_string());
        let known = for_model(&r, "昆山");
        assert_eq!((&known["city"], &known["place"]), (&json!("昆山"), &json!("中国 江苏省 苏州市 昆山")));
        assert_eq!((&known["now"]["temperature"], &known["now"]["text"]), (&json!(8.0), &json!("小雨")));
        let days: Vec<&str> = known["days"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(days.len(), DAYS);
        assert!(days[0].starts_with(&format!("{}月{}日 星期", today.month(), today.day())), "{}", days[0]);
        assert!(
            days[0].ends_with(" 今天 小雨 4到10度 降水概率90%") && days[1].contains(" 明天 阴 -2到8度"),
            "{days:?}"
        );
    }

    #[test]
    fn yesterday_is_left_out() {
        let today = jiff::Timestamp::now().to_zoned_datetime(TimeZone::get("Asia/Shanghai").unwrap()).date();
        let r = report(today.yesterday().unwrap());
        assert_eq!(r.coming()[0].condition, "阴");
        let known = HashMap::from([("昆山".into(), Entry { data: Some(r), ..Default::default() })]);
        let cities = ["上海", "昆山", "北京"].map(String::from);
        let page = scene(&cities, 1, &known);
        assert_eq!((page.high, page.coming[0].name.as_str()), (Some(8.0), "明天"));
        assert_eq!(page.beside, Some(("上海".into(), "北京".into())));
        assert_eq!(scene(&cities[..1], 0, &known).beside, None);
        let days = forecast(&cities, 1, &known).days;
        assert_eq!((days.len(), days[0].name.as_str(), days[2].name.as_str()), (5, "今天", "后天"));
        assert!(days[3].name.starts_with('周') && days[0].date.len() == 5);
    }
}
