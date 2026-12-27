use crate::{
    Res,
    commands::{Plan, plan},
    devices::Lamp,
    protocol::{Op, color},
    queue::{Queue, Work},
    state::State,
};
use serde_json::{Value, json};
fn message(s: impl AsRef<str>) -> Value {
    json!({"message":s.as_ref().chars().take(500).collect::<String>()})
}
fn option(v: &str, name: &str) -> Value {
    json!({"value":v,"label":name})
}
fn ask(step: &str, label: &str) -> Value {
    json!({"prompt":{"step":step,"label":label,"type":"text"}})
}
fn choose(step: &str, label: &str, items: Vec<Value>) -> Value {
    if items.is_empty() {
        return message("Нет подходящих устройств");
    }
    json!({"prompt":{"step":step,"label":label,"type":"select","options":items}})
}
fn field<'a>(p: &'a Value, k: &str) -> &'a str {
    p[k].as_str().unwrap_or("").trim()
}
fn found(s: &State) -> Value {
    let list = s
        .found
        .iter()
        .filter(|(mac, _)| !s.lamps.iter().any(|d| d.mac == *mac))
        .map(|(mac, name)| option(mac, &format!("{name} · {mac}")))
        .collect::<Vec<_>>();
    if list.is_empty() {
        return message(if s.found.is_empty() {
            "Новых устройств нет. Запустите поиск Bluetooth"
        } else {
            "Все найденные устройства уже добавлены"
        });
    }
    choose("found", "Добавить найденный светильник", list)
}
fn setup(s: &mut State, step: &str, val: &str) -> Res<Value> {
    if step == "found" {
        let (mac, name) = s
            .found
            .iter()
            .find(|x| x.0 == val)
            .ok_or("Повторите поиск Bluetooth")?;
        let mut profiles = vec![option("53", "MELK-OC21 53"), option("09", "MELK-OC21 09")];
        if name.ends_with(" 09") {
            profiles.reverse()
        }
        return Ok(choose(
            &format!("add-{}", mac.replace(':', "").to_ascii_lowercase()),
            "Подтвердите совместимый профиль GATT",
            profiles,
        ));
    }
    if step.is_empty() {
        return Ok(choose(
            "manage",
            "Устройства, добавленные из поиска",
            s.lamps
                .iter()
                .filter(|d| d.scanned)
                .map(|d| option(&d.code(), &d.name))
                .collect(),
        ));
    }
    let (kind, code) = step.split_once('-').unwrap_or((step, val));
    if kind == "add" {
        let mac = s
            .found
            .iter()
            .find(|x| x.0.replace(':', "").eq_ignore_ascii_case(code))
            .ok_or("Повторите поиск")?
            .0
            .clone();
        s.edit("add", &mac, val)?;
        let name = &s
            .lamps
            .iter()
            .find(|d| d.mac == mac)
            .ok_or("Не удалось добавить")?
            .name;
        return Ok(message(format!(
            "Добавлено — {name}. Изменить имя можно через «Настроить найденные»."
        )));
    }
    let lamp = s
        .lamps
        .iter()
        .find(|d| d.scanned && d.code() == code)
        .ok_or("Устройство больше не доступно")?;
    let mac = lamp.mac.clone();
    let prompt = match kind {
        "manage" => choose(
            &format!("edit-{code}"),
            &lamp.name,
            vec![
                option("name", "Переименовать"),
                option("aliases", "Голосовые имена"),
                option("profile", "Профиль GATT"),
                option("delete", "Удалить из реестра"),
            ],
        ),
        "edit" => match val {
            "name" => ask(&format!("name-{code}"), "Новое имя"),
            "aliases" => ask(
                &format!("aliases-{code}"),
                "Другие имена через запятую. Знак минус очистит список",
            ),
            "profile" => choose(
                &format!("profile-{code}"),
                "Профиль GATT",
                vec![option("53", "53"), option("09", "09")],
            ),
            "delete" => choose(
                &format!("delete-{code}"),
                &format!("Удалить «{}» из LotusLamp G?", lamp.name),
                vec![option("no", "Отмена"), option("yes", "Удалить")],
            ),
            _ => return Err("Выберите действие".into()),
        },
        "delete" if val != "yes" => message("Удаление отменено"),
        "delete" | "profile" | "aliases" | "name" => {
            s.edit(
                kind,
                &mac,
                if kind == "aliases" && val == "-" {
                    ""
                } else {
                    val
                },
            )?;
            message(if kind == "delete" {
                "Устройство удалено"
            } else {
                "Изменения сохранены"
            })
        }
        _ => return Err("Повторите выбор устройства".into()),
    };
    Ok(prompt)
}
enum Next {
    Now(Value),
    Send(Plan),
}
fn handle(s: &mut State, action: &str, step: &str, val: &str) -> Res<Next> {
    if action == "history" {
        let mut entries = vec![format!("В очереди и работе — {}", s.pending)];
        if !s.warning.is_empty() {
            entries.push(s.warning.clone())
        }
        for r in s.history.iter().take(6) {
            entries.push(format!("№{} · {}", r["ticket"], field(r, "message")))
        }
        return Ok(Next::Now(message(entries.join("\n"))));
    }
    if !s.warning.is_empty() {
        return Err(s.warning.clone());
    }
    if matches!(action, "scan" | "found" | "manage") {
        if action == "found" && step.is_empty() {
            return Ok(Next::Now(found(s)));
        }
        return Ok(Next::Now(setup(s, step, val)?));
    }
    if !matches!(
        action,
        "on" | "off" | "state" | "brightness" | "color" | "preset" | "mode" | "speed"
    ) {
        return Err("Неизвестное действие панели".into());
    }
    if step.is_empty() {
        let mut opts = s
            .lamps
            .iter()
            .filter(|d| action != "preset" || !d.scanned)
            .map(|d| option(&d.code(), &d.name))
            .collect::<Vec<_>>();
        if action != "state" && opts.len() > 1 {
            opts.push(option(
                "all",
                if action == "preset" {
                    "Все с пресетом"
                } else {
                    "Все светильники"
                },
            ))
        }
        return Ok(Next::Now(choose("target", "Выберите светильник", opts)));
    }
    let code = if step == "target" {
        val
    } else {
        step.strip_prefix("set-").ok_or("Начните действие заново")?
    };
    let targets: Vec<Lamp> = s
        .lamps
        .iter()
        .filter(|d| (d.code() == code || code == "all") && (action != "preset" || !d.scanned))
        .cloned()
        .collect();
    let first = targets.first().ok_or("Нет выбранного устройства")?;
    if action == "state" {
        return Ok(Next::Now(message(s.describe(first))));
    }
    if action == "preset" {
        return Ok(Next::Send(
            targets
                .into_iter()
                .map(|d| {
                    let v = vec![d.rgb, d.level];
                    (d, v)
                })
                .collect(),
        ));
    }
    let op = if matches!(action, "on" | "off") {
        Op::Power(action == "on")
    } else if step == "target" {
        let label = match action {
            "color" => "Цвет — название, #RRGGBB или R,G,B",
            "brightness" => "Яркость от 1 до 100%",
            "mode" => "Номер эффекта 0–212. Возможны вспышки",
            "speed" => "Скорость эффекта 0–100",
            _ => unreachable!(),
        };
        return Ok(Next::Now(ask(&format!("set-{code}"), label)));
    } else if action == "color" {
        color(val)?
    } else {
        Op::number(
            action,
            val.trim_end_matches('%')
                .trim()
                .parse()
                .map_err(|_| "Укажите целое число")?,
        )?
    };
    Ok(Next::Send(plan(targets, &[op])?))
}
impl Queue {
    pub async fn panel(&self, p: &Value) -> Res<Value> {
        let (a, t, v) = (field(p, "action"), field(p, "step"), field(p, "value"));
        if a == "scan" && t.is_empty() {
            let r = self.push(Work::Scan, false)?.wait(17).await?;
            return Ok(if r["status"] == "scanned" {
                found(&self.data.lock().unwrap())
            } else if r["status"] == "pending" {
                message("Поиск продолжается. После завершения нажмите «Найденные устройства».")
            } else {
                message(field(&r, "message"))
            });
        }
        let next = handle(&mut self.data.lock().unwrap(), a, t, v)?;
        Ok(match next {
            Next::Now(v) => v,
            Next::Send(plan) => {
                let r = self.push(Work::Lights(plan), false)?.wait(17).await?;
                message(field(&r, "message"))
            }
        })
    }
}
