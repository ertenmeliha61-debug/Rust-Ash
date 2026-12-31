//! Times in words, for people.

use crate::cron::{ALL_HOURS, Cron, WEEKEND, WORKDAYS, values};
use ash::describe::Said;
use std::time::Duration;

const WEEKDAYS: [[&str; 5]; 7] = [
    ["일", "日", "Sunday", "日", "日"],
    ["월", "月", "Monday", "一", "一"],
    ["화", "火", "Tuesday", "二", "二"],
    ["수", "水", "Wednesday", "三", "三"],
    ["목", "木", "Thursday", "四", "四"],
    ["금", "金", "Friday", "五", "五"],
    ["토", "土", "Saturday", "六", "六"],
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

impl Cron {
    /// The times in words, such as `On weekdays at 09:00`. Unusual ones are the expression itself.
    pub fn describe(&self) -> Said {
        self.pace().or_else(|| self.times_of_days()).unwrap_or_else(|| {
            let code = "{cron}";
            Said::new(code, code, code, code, code).with("cron", self.as_str())
        })
    }
    /// Every few seconds, minutes or hours.
    fn pace(&self) -> Option<Said> {
        if !self.is_every_day() {
            return None;
        }
        let single = |bits: u64| values(bits).next().filter(|_| bits.count_ones() == 1);
        let (minute, every_hour) = (single(self.minutes), self.hours == ALL_HOURS);
        if self.seconds != 1 {
            let pace = pace_of(self.seconds, 60)?;
            let all_minutes = pace_of(self.minutes, 60) == Some(1);
            return (all_minutes && every_hour).then(|| every(pace, Unit::Second));
        }
        if every_hour && let Some(pace) = pace_of(self.minutes, 60) {
            return Some(every(pace, Unit::Minute));
        }
        match (minute?, pace_of(self.hours, 24)?) {
            (0, 1) => Some(Said::new(
                "매시 정각",
                "毎時0分",
                "Every hour, on the hour",
                "每小時整點",
                "每小时整点",
            )),
            (0, pace) => Some(every(pace, Unit::Hour)),
            (minute, 1) => {
                let said = Said::new(
                    "매시 {minute}분",
                    "毎時{minute}分",
                    "At minute {minute} of every hour",
                    "每小時的第 {minute} 分鐘",
                    "每小时的第 {minute} 分钟",
                );
                Some(said.with("minute", minute.to_string()))
            }
            (minute, pace) => {
                let said = Said::new(
                    "{pace}시간마다 {minute}분에",
                    "{pace}時間ごと、{minute}分に",
                    "Every {pace} hours, at minute {minute}",
                    "每 {pace} 小時，在第 {minute} 分鐘",
                    "每 {pace} 小时，在第 {minute} 分钟",
                );
                Some(said.with("pace", pace.to_string()).with("minute", minute.to_string()))
            }
        }
    }
    fn is_every_day(&self) -> bool {
        self.every_day_of_month() && self.every_weekday() && self.months.count_ones() == 12
    }
    /// At a few times on some days.
    fn times_of_days(&self) -> Option<Said> {
        let count = self.hours.count_ones() * self.minutes.count_ones();
        if self.seconds != 1 || count > 4 {
            return None;
        }
        let times: Vec<String> = values(self.hours)
            .flat_map(|hour| {
                values(self.minutes).map(move |minute| format!("{hour:02}:{minute:02}"))
            })
            .collect();
        let days = self.days_in_words()?;
        let at =
            [times.join(", "), times.join("、"), and(&times), times.join("、"), times.join("、")];
        let [ko, ja, en, tw, cn]: [String; 5] = std::array::from_fn(|language| {
            let between = if language == 2 { " at " } else { " " };
            format!("{}{between}{}", days[language], at[language])
        });
        Some(Said::new(&ko, &ja, &en, &tw, &cn))
    }
    fn days_in_words(&self) -> Option<[String; 5]> {
        let owned = |texts: [&str; 5]| Some(texts.map(str::to_owned));
        let every_month = self.months.count_ones() == 12;
        if self.is_every_day() {
            return owned(["매일", "毎日", "Every day", "每天", "每天"]);
        }
        if self.every_day_of_month() && every_month {
            return match self.weekdays {
                WORKDAYS => owned(["평일", "平日", "On weekdays", "平日", "工作日"]),
                WEEKEND => owned(["주말", "土日", "On weekends", "週末", "周末"]),
                weekdays => {
                    let names = |language: usize| -> Vec<&str> {
                        let monday_first = values(weekdays >> 1).map(|day| day as usize + 1);
                        let sunday = values(weekdays & 1).map(|day| day as usize);
                        monday_first.chain(sunday).map(|day| WEEKDAYS[day][language]).collect()
                    };
                    let every = |week: &str, language: usize| -> String {
                        let days = names(language).into_iter().map(|day| format!("{week}{day}"));
                        format!("每{}", days.collect::<Vec<_>>().join("、"))
                    };
                    Some([
                        format!("매주 {}요일", names(0).join("·")),
                        format!("毎週{}曜日", names(1).join("・")),
                        format!("Every {}", and(&names(2))),
                        every("週", 3),
                        every("周", 4),
                    ])
                }
            };
        }
        if !self.every_weekday() || (self.last_day && self.days != 0) {
            return None;
        }
        if self.last_day {
            let last = [
                "매월 말일",
                "毎月末日",
                "On the last day of each month",
                "每月最後一天",
                "每月最后一天",
            ];
            return owned(last).filter(|_| every_month);
        }
        let days: Vec<u32> = values(self.days).collect();
        if every_month && days.len() <= 4 {
            let list = |form: &str, between: &str| {
                let days = days.iter().map(|day| form.replace("{}", &day.to_string()));
                days.collect::<Vec<_>>().join(between)
            };
            let ordinals: Vec<String> = days.iter().map(|day| ordinal(*day)).collect();
            let chinese = format!("每月 {}", list("{} 日", "、"));
            return Some([
                format!("매월 {}", list("{}일", "·")),
                format!("毎月{}", list("{}日", "・")),
                format!("On the {} of each month", and(&ordinals)),
                chinese.clone(),
                chinese,
            ]);
        }
        let mut months = values(self.months);
        let (Some(month), None, [day]) = (months.next(), months.next(), &days[..]) else {
            return None;
        };
        let name = MONTHS[month as usize - 1];
        Some([
            format!("매년 {month}월 {day}일"),
            format!("毎年{month}月{day}日"),
            format!("Every year on {name} {day}"),
            format!("每年 {month} 月 {day} 日"),
            format!("每年 {month} 月 {day} 日"),
        ])
    }
}
/// The number that all values are multiples of, when they come at the same pace all the time.
fn pace_of(bits: u64, count: u32) -> Option<u32> {
    let is_pace = |pace: &u32| {
        count.is_multiple_of(*pace)
            && bits == (0..count).step_by(*pace as usize).fold(0, |b, v| b | 1 << v)
    };
    (1..=count / 2).find(is_pace)
}
fn and(items: &[impl AsRef<str>]) -> String {
    let items: Vec<&str> = items.iter().map(AsRef::as_ref).collect();
    match &items[..] {
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
        [] => String::new(),
    }
}
fn ordinal(number: u32) -> String {
    let ending = match (number % 10, number % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{number}{ending}")
}

#[derive(Clone, Copy)]
enum Unit {
    Second,
    Minute,
    Hour,
    Day,
}
fn every(count: u32, unit: Unit) -> Said {
    let said = match (unit, count) {
        (Unit::Second, 1) => Said::new("1초마다", "1秒ごと", "Every second", "每秒", "每秒"),
        (Unit::Minute, 1) => Said::new("1분마다", "1分ごと", "Every minute", "每分鐘", "每分钟"),
        _ => Said::new("{time}마다", "{time}ごと", "Every {time}", "每 {time}", "每 {time}"),
    };
    said.with("time", amount(count.into(), unit))
}
fn amount(count: u64, unit: Unit) -> Said {
    let one = |one: &'static str, many: &'static str| if count == 1 { one } else { many };
    let said = match unit {
        Unit::Second => {
            Said::new("{n}초", "{n}秒", one("{n} second", "{n} seconds"), "{n} 秒", "{n} 秒")
        }
        Unit::Minute => {
            Said::new("{n}분", "{n}分", one("{n} minute", "{n} minutes"), "{n} 分鐘", "{n} 分钟")
        }
        Unit::Hour => {
            Said::new("{n}시간", "{n}時間", one("{n} hour", "{n} hours"), "{n} 小時", "{n} 小时")
        }
        Unit::Day => Said::new("{n}일", "{n}日", one("{n} day", "{n} days"), "{n} 天", "{n} 天"),
    };
    said.with("n", count.to_string())
}
/// `10 minutes`
pub(crate) fn duration(time: Duration) -> Said {
    let seconds = time.as_secs();
    let units = [(86_400, Unit::Day), (3600, Unit::Hour), (60, Unit::Minute)];
    let whole =
        units.into_iter().find(|(size, _)| seconds >= *size && seconds.is_multiple_of(*size));
    match whole {
        Some((size, unit)) => amount(seconds / size, unit),
        None => amount(seconds, Unit::Second),
    }
}
