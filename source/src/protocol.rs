use crate::Res;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Power(bool),
    Rgb(u32),
    Level(u8),
    Mode(u8),
    Speed(u8),
}

impl Op {
    pub fn number(key: &str, n: u64) -> Res<Self> {
        match key {
            "brightness" if (1..=100).contains(&n) => Ok(Self::Level(n as u8)),
            "mode" if n <= 212 => Ok(Self::Mode(n as u8)),
            "speed" if n <= 100 => Ok(Self::Speed(n as u8)),
            "mode" => Err("Номер эффекта от 0 до 212".into()),
            "speed" => Err("Скорость от 0 до 100".into()),
            _ => Err("Яркость от 1 до 100 процентов".into()),
        }
    }
    pub fn frame(self) -> String {
        match self {
            Self::Power(true) => "7E0704FF00010201EF".into(),
            Self::Power(false) => "7E07040000000201EF".into(),
            Self::Level(v) => format!("7E0401{v:02X}01FF0201EF"),
            Self::Rgb(v) => format!("7E070503{v:06X}10EF"),
            Self::Mode(v) => format!("7E0503{v:02X}06FFFF00EF"),
            Self::Speed(v) => format!("7E0402{v:02X}FFFFFF00EF"),
        }
    }
    pub fn record(self, s: &mut Value) {
        match self {
            Self::Power(v) => s["power"] = json!(v),
            Self::Level(v) => s["brightness"] = json!(v),
            Self::Rgb(v) => {
                s["color"] = json!(format!("#{v:06X}"));
                if let Some(o) = s.as_object_mut() {
                    o.remove("mode");
                }
            }
            Self::Mode(v) => {
                s["mode"] = json!(v);
                if let Some(o) = s.as_object_mut() {
                    o.remove("color");
                }
            }
            Self::Speed(v) => s["speed"] = json!(v),
        }
    }
}
pub fn norm(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
pub fn color(s: &str) -> Res<Op> {
    let n = norm(s);
    let h = n
        .strip_prefix('#')
        .or_else(|| n.strip_prefix("0x"))
        .unwrap_or(&n);
    if h.len() == 6 && h.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Ok(Op::Rgb(u32::from_str_radix(h, 16).unwrap()));
    }
    if n.contains(',') {
        let channels: Vec<_> = n.split(',').map(|s| s.trim().parse::<u8>()).collect();
        if let [Ok(r), Ok(g), Ok(b)] = channels.as_slice() {
            return Ok(Op::Rgb(u32::from_be_bytes([0, *r, *g, *b])));
        }
    }
    let name = n
        .strip_suffix(" цветом")
        .or_else(|| n.strip_suffix(" цвет"))
        .unwrap_or(&n);
    for (stem, code) in [
        ("красн", 0xff0000),
        ("зелен", 0x00ff00),
        ("син", 0x0000ff),
        ("бел", 0xffffff),
        ("теплый бел", 0xffd5a1),
        ("холодный бел", 0xddeaff),
        ("желт", 0xffff00),
        ("голуб", 0x00bfff),
        ("бирюзов", 0x00ffdd),
        ("оранжев", 0xff8000),
        ("фиолетов", 0x8000ff),
        ("розов", 0xff69b4),
        ("пурпурн", 0xff00ff),
        ("сиренев", 0xc080ff),
        ("салатов", 0x80ff00),
    ] {
        if let Some(end) = name.strip_prefix(stem) {
            if matches!(
                end,
                "ая" | "яя"
                    | "ый"
                    | "ий"
                    | "ой"
                    | "ые"
                    | "ие"
                    | "ей"
                    | "ым"
                    | "им"
                    | "ыми"
                    | "ими"
                    | "ого"
                    | "его"
                    | "ую"
                    | "юю"
                    | "ое"
                    | "ее"
                    | "ом"
                    | "ем"
            ) {
                return Ok(Op::Rgb(code));
            }
        }
    }
    Err("Укажите цвет по названию, #RRGGBB или три числа 0–255 через запятую".into())
}
pub fn parse_color(v: &Value) -> Res<Op> {
    match v.as_u64() {
        Some(n) if n <= 0xffffff => Ok(Op::Rgb(n as u32)),
        _ => color(v.as_str().unwrap_or("")),
    }
}
