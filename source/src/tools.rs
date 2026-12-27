use crate::{
    Res,
    commands::plan,
    devices::Lamp,
    protocol::{Op, parse_color},
    queue::{Queue, Work},
};
use serde_json::{Value, json};

const LIST: &str = "lotuslamp_list_devices";
const POWER: &str = "lotuslamp_set_power";
const COLOR: &str = "lotuslamp_set_color";
const LEVEL: &str = "lotuslamp_set_brightness";
const STATE: &str = "lotuslamp_get_state";
const DISCOVER: &str = "lotuslamp_discover";
const GROUP: &str = "lotuslamp_group_control";

pub fn schema() -> Vec<Value> {
    let device = json!({"type":"string","description":"ID или имя светильника LotusLamp"});
    let power = json!({"type":"boolean"});
    let color = json!({"type":"string","description":"Название цвета по-русски или #RRGGBB"});
    let level = json!({"type":"integer","minimum":1,"maximum":100});
    let targets = json!({"type":"array","items":{"type":"string"},"minItems":1,"maxItems":32,"description":"ID или имена. Для всех укажи единственное значение all"});
    let mut tools = vec![];
    let mut add = |name: &str, desc: &str, properties: Value, required: Value| {
        tools.push(json!({"type":"function","name":name,"description":desc,
   "parameters":{"type":"object","properties":properties,"required":required,"additionalProperties":false}}))
    };
    add(
        LIST,
        "Список светильников LotusLamp с именами и ID",
        json!({}),
        json!([]),
    );
    add(
        STATE,
        "Последние отправленные команды и доступность, без физического считывания. Без device — все. ticket — результат фоновой операции.",
        json!({"device":device,"ticket":{"type":"integer","minimum":1}}),
        json!([]),
    );
    add(
        DISCOVER,
        "Поиск новых BLE MELK-OC21 без регистрации",
        json!({}),
        json!([]),
    );
    add(
        POWER,
        "Питание светильника. pending означает ожидание, не успех.",
        json!({"device":device,"power":power}),
        json!(["device", "power"]),
    );
    add(
        COLOR,
        "Цвет светильника. pending означает ожидание.",
        json!({"device":device,"color":color}),
        json!(["device", "color"]),
    );
    add(
        LEVEL,
        "Яркость светильника в процентах. pending означает ожидание.",
        json!({"device":device,"brightness":level}),
        json!(["device", "brightness"]),
    );
    add(
        GROUP,
        "Группа или комбинированная команда. Задай одно или несколько действий. При pending не повторяй, используй get_state с ticket.",
        json!({"devices":targets,"power":power,"brightness":level,"color":color,"mode":{"type":"integer","minimum":0,"maximum":212},"speed":{"type":"integer","minimum":0,"maximum":100}}),
        json!(["devices"]),
    );
    tools
}
fn find(lamps: &[Lamp], v: &Value) -> Res<Lamp> {
    let key = v.as_str().ok_or("Укажите устройство")?;
    lamps
        .iter()
        .find(|d| d.matches(key))
        .cloned()
        .ok_or("Нет такого устройства LotusLamp".into())
}
impl Queue {
    pub async fn tool(&self, p: &Value) -> Res<Value> {
        let name = p["name"].as_str().unwrap_or("");
        let args = &p["arguments"];
        let allowed: &[&str] = match name {
            STATE => &["device", "ticket"],
            LIST | DISCOVER => &[],
            POWER => &["device", "power"],
            COLOR => &["device", "color"],
            LEVEL => &["device", "brightness"],
            GROUP => &["devices", "power", "color", "brightness", "mode", "speed"],
            _ => return Err("Неизвестный инструмент".into()),
        };
        if !args.is_object()
            || args
                .as_object()
                .unwrap()
                .keys()
                .any(|k| !allowed.contains(&k.as_str()))
        {
            return Err("Проверьте аргументы инструмента".into());
        }
        let lamps = {
            let s = self.data.lock().unwrap();
            if name == STATE {
                if let Some(t) = args.get("ticket") {
                    let n = t
                        .as_u64()
                        .filter(|n| *n > 0 && *n <= s.seq)
                        .ok_or("Операция не найдена")?;
                    if let Some(r) = s.history.iter().find(|h| h["ticket"] == n) {
                        return Ok(r.clone());
                    }
                    if n > s.seq - s.pending as u64 {
                        return Ok(json!({"status":"pending","ticket":n}));
                    }
                    return Err("Результат вышел из истории".into());
                }
                let devices = if let Some(v) = args.get("device") {
                    vec![s.device(&find(&s.lamps, v)?)]
                } else {
                    s.lamps.iter().map(|d| s.device(d)).collect()
                };
                return Ok(json!({"devices":devices,"pending":s.pending,"warning":s.warning}));
            }
            if !s.warning.is_empty() {
                return Err(s.warning.clone());
            }
            if name == LIST {
                return Ok(json!({"devices":s.lamps.iter().map(Lamp::info).collect::<Vec<_>>()}));
            }
            s.lamps.clone()
        };
        let work = if name == DISCOVER {
            Work::Scan
        } else {
            let targets = if name == GROUP {
                let list = args["devices"]
                    .as_array()
                    .filter(|a| !a.is_empty() && a.len() <= 32)
                    .ok_or("Выберите устройства")?;
                if list.len() == 1 && list[0] == "all" {
                    lamps
                } else {
                    let mut chosen: Vec<Lamp> = vec![];
                    for v in list {
                        let d = find(&lamps, v)?;
                        if !chosen.iter().any(|x| x.id == d.id) {
                            chosen.push(d)
                        }
                    }
                    chosen
                }
            } else {
                vec![find(&lamps, &args["device"])?]
            };
            let mut ops = vec![];
            if let Some(v) = args.get("power") {
                ops.push(Op::Power(
                    v.as_bool().ok_or("Питание задаётся true или false")?,
                ))
            }
            if let Some(c) = args.get("color") {
                ops.push(parse_color(c)?)
            }
            for key in ["brightness", "mode", "speed"] {
                if let Some(v) = args.get(key) {
                    ops.push(Op::number(key, v.as_u64().ok_or("Ожидается целое число")?)?)
                }
            }
            if (ops.len() > 1 && ops[0] == Op::Power(false))
                || (args.get("mode").is_some() && args.get("color").is_some())
            {
                return Err("Несовместимые действия".into());
            }
            Work::Lights(plan(targets, &ops)?)
        };
        self.push(work, false)?.wait(11).await
    }
}
