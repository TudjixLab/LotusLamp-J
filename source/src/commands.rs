use crate::{
    Res,
    devices::Lamp,
    protocol::{Op, color, norm},
};

pub type Plan = Vec<(Lamp, Vec<Op>)>;
pub fn plan(devices: Vec<Lamp>, ops: &[Op]) -> Res<Plan> {
    if devices.is_empty() {
        return Err("Нет выбранных светильников".into());
    }
    if ops.is_empty() {
        return Err("Укажите действие".into());
    }
    Ok(devices.into_iter().map(|d| (d, ops.to_vec())).collect())
}
fn brightness(s: &str) -> Option<Res<Op>> {
    let n = s.strip_prefix("на ").unwrap_or(s);
    let n = n
        .trim_end_matches('%')
        .trim_end()
        .trim_end_matches(" процентов")
        .trim_end_matches(" процента")
        .trim_end_matches(" процент");
    let v = match n {
        "сто" | "максимум" => 100,
        "минимум" => 1,
        "десять" => 10,
        "двадцать" => 20,
        "тридцать" => 30,
        "сорок" => 40,
        "пятьдесят" | "половину" => 50,
        "шестьдесят" => 60,
        "семьдесят" => 70,
        "восемьдесят" => 80,
        "девяносто" => 90,
        _ => n.parse().ok()?,
    };
    Some(Op::number("brightness", v))
}
fn one(s: &str) -> Option<Res<Op>> {
    let s = s
        .strip_prefix("сделай ")
        .or_else(|| s.strip_prefix("установи "))
        .or_else(|| s.strip_prefix("поставь "))
        .unwrap_or(s);
    let s = s
        .strip_prefix("его ")
        .or_else(|| s.strip_prefix("ее "))
        .or_else(|| s.strip_prefix("их "))
        .unwrap_or(s);
    for (p, key) in [
        ("режим ", "mode"),
        ("эффект ", "mode"),
        ("скорость ", "speed"),
    ] {
        if let Some(val) = s.strip_prefix(p) {
            return Some(Op::number(key, val.parse().ok()?));
        }
    }
    if let Some(n) = brightness(s.strip_prefix("яркость ").unwrap_or(s)) {
        return Some(n);
    }
    let name = s
        .strip_prefix("цвет ")
        .or_else(|| s.strip_prefix("в "))
        .or_else(|| s.strip_prefix("на "))
        .unwrap_or(s);
    color(name).ok().map(Ok)
}
fn parse_ops(head: &str, tail: &str) -> Option<Res<Vec<Op>>> {
    let mut ops = vec![];
    let mut rest = tail;
    match head {
        "включи" | "включить" | "зажги" | "вруби" => {
            ops.push(Op::Power(true));
            rest = rest.strip_prefix("и ").unwrap_or(rest);
        }
        "выключи" | "выключить" | "погаси" | "отключи" if tail.is_empty() =>
        {
            return Some(Ok(vec![Op::Power(false)]));
        }
        "яркость" | "установи яркость" | "поставь яркость" | "сделай яркость" =>
        {
            return Some(brightness(tail)?.map(|x| vec![x]));
        }
        "режим" | "эффект" | "скорость" => {
            return Some(one(&format!("{head} {tail}"))?.map(|x| vec![x]));
        }
        "сделай"
        | "поставь"
        | "установи"
        | "покрась"
        | "цвет"
        | "измени цвет"
        | "поменяй цвет"
        | "сделай цвет" => {}
        _ => return None,
    }
    if !rest.is_empty() {
        for part in rest.split(" и ") {
            let op = match one(part)? {
                Ok(x) => x,
                Err(e) => return Some(Err(e)),
            };
            if ops.len() >= 4
                || ops
                    .iter()
                    .any(|a| std::mem::discriminant(a) == std::mem::discriminant(&op))
            {
                return None;
            }
            ops.push(op);
        }
    }
    if ops.is_empty() { None } else { Some(Ok(ops)) }
}
pub fn voice(text: &str, lamps: &[Lamp]) -> Option<Res<Plan>> {
    if text.len() > 512 {
        return None;
    }
    let raw = norm(&text.replace([',', '!', '.', '?'], " "));
    let text = raw
        .strip_prefix("лотус ламп ")
        .or_else(|| raw.strip_prefix("лотусламп "))
        .unwrap_or(&raw);
    let text = text.strip_prefix("пожалуйста ").unwrap_or(text);
    let text = text.strip_suffix(" пожалуйста").unwrap_or(text);
    let mut targets: Vec<(&str, Option<usize>)> = [
        "все освещение",
        "все лампы",
        "обе лампы",
        "весь свет",
        "оба светильника",
        "все светильники",
        "гирлянду и торшер",
        "торшер и гирлянду",
    ]
    .into_iter()
    .map(|s| (s, None))
    .collect();
    for (i, d) in lamps.iter().enumerate() {
        targets.extend(d.names.iter().map(|s| (s.as_str(), Some(i))))
    }
    targets.sort_by_key(|x| std::cmp::Reverse(x.0.len()));
    for (name, idx) in targets {
        let Some((head, tail)) = text.split_once(&format!(" {name}")) else {
            continue;
        };
        if !tail.is_empty() && !tail.starts_with(' ') {
            continue;
        }
        let Some(ops) = parse_ops(head, tail.trim()) else {
            continue;
        };
        let selected = if let Some(i) = idx {
            vec![lamps[i].clone()]
        } else if name.contains(" и ") {
            let pair: Vec<_> = lamps
                .iter()
                .filter(|d| d.matches("гирлянду") || d.matches("торшер"))
                .cloned()
                .collect();
            if pair.len() != 2 {
                return None;
            }
            pair
        } else if (name.starts_with("обе ") || name.starts_with("оба ")) && lamps.len() != 2 {
            return Some(Err("Уточните, какие два светильника выбрать".into()));
        } else {
            lamps.to_vec()
        };
        return Some(ops.and_then(|ops| plan(selected, &ops)));
    }
    None
}
