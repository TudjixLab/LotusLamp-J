use crate::{
    Res,
    devices::{self, Lamp},
    protocol::Op,
};
use serde_json::{Map, Value, json};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
pub type Shared = Arc<Mutex<State>>;
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub struct State {
    pub lamps: Vec<Lamp>,
    pub found: Vec<(String, String)>,
    pub history: VecDeque<Value>,
    pub speak: bool,
    pub pending: usize,
    pub seq: u64,
    pub warning: String,
    rows: Vec<Value>,
    file: Value,
}
fn commit(value: &Value) -> Res<()> {
    let path = "lotus-data.json";
    let temp = "lotus-data.tmp";
    let save = || -> std::io::Result<()> {
        let mut f = File::options()
            .write(true)
            .truncate(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(temp)?;
        f.write_all(value.to_string().as_bytes())?;
        f.sync_all()?;
        fs::rename(temp, path)?;
        File::open(".")?.sync_all()
    };
    save().map_err(|e| format!("Ошибка сохранения данных ({})", e.kind()))
}
impl State {
    pub fn load(settings: &Map<String, Value>) -> Res<Self> {
        let mut file: Value = match fs::read("lotus-data.json") {
            Ok(b) => serde_json::from_slice(&b).map_err(|_| "Повреждён файл lotus-data.json")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({"extra":[],"states":{}}),
            Err(_) => return Err("Нет доступа к данным плагина".into()),
        };
        if !file["extra"].is_array() || !file["states"].is_object() {
            return Err("Неверный формат данных LotusLamp".into());
        }
        for state in file["states"].as_object_mut().unwrap().values_mut() {
            if !state.is_object()
                || !(state["last_sent"].is_object() || state["last_sent"].is_null())
            {
                return Err("Неверный формат состояния".into());
            }
            state["availability"] = json!("unknown");
        }
        let mut s = State {
            lamps: vec![],
            rows: vec![],
            found: vec![],
            history: VecDeque::new(),
            pending: 0,
            seq: 0,
            speak: true,
            warning: String::new(),
            file,
        };
        if let Err(e) = s.configure(settings) {
            s.warning = format!("Проверьте настройки. {e}");
            eprintln!("{}", s.warning);
        }
        Ok(s)
    }
    pub fn configure(&mut self, settings: &Map<String, Value>) -> Res<()> {
        let rows = if let Some(rows) = settings.get("lamps") {
            rows.clone()
        } else {
            let m: Value = serde_json::from_str(include_str!("../plugin.json"))
                .map_err(|_| "Неверный манифест")?;
            m["settings"][0]["default"].clone()
        };
        let rows = rows.as_array().ok_or("Неверный список светильников")?;
        let mut next = self.file.clone();
        // Запись, вручную перенесённая в карточки, заменяет соответствующую запись из поиска.
        next["extra"].as_array_mut().unwrap().retain(|v| {
            !rows.iter().any(|r| {
                devices::address(r["mac"].as_str().unwrap_or("")).is_ok_and(|x| x == v["mac"])
            })
        });
        self.update(rows, next)?;
        self.rows = rows.clone();
        self.speak = settings
            .get("speak")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        self.warning.clear();
        Ok(())
    }
    fn update(&mut self, rows: &[Value], mut next: Value) -> Res<()> {
        let lamps = devices::parse(rows, next["extra"].as_array().unwrap())?;
        next["states"]
            .as_object_mut()
            .unwrap()
            .retain(|id, _| lamps.iter().any(|d| d.id == *id));
        if self.file != next {
            commit(&next)?
        }
        self.file = next;
        self.lamps = lamps;
        Ok(())
    }
    pub fn edit(&mut self, op: &str, mac: &str, val: &str) -> Res<()> {
        if self.pending != 0 {
            return Err("Дождитесь окончания операций".into());
        }
        let mut next = self.file.clone();
        let extra = next["extra"].as_array_mut().unwrap();
        if op == "add" {
            let model = &self
                .found
                .iter()
                .find(|x| x.0 == mac)
                .ok_or("Повторите поиск Bluetooth")?
                .1;
            let m = mac.replace(':', "");
            extra.push(
                json!({"mac":mac,"name":format!("Лампа {}",&m[8..]),"profile":val,"model":model}),
            );
        } else {
            let i = extra
                .iter()
                .position(|v| v["mac"] == mac)
                .ok_or("Светильник не найден")?;
            match op {
                "delete" => {
                    extra.remove(i);
                }
                "name" | "aliases" | "profile" => extra[i][op] = json!(val.trim()),
                _ => return Err("Неизвестное изменение".into()),
            }
        }
        self.update(&self.rows.clone(), next)
    }
    pub fn mark(&mut self, lamp: &Lamp, op: Op, r: &Res<()>) -> Res<()> {
        if !self.lamps.iter().any(|d| d.id == lamp.id) {
            return Ok(());
        }
        let s = &mut self.file["states"][&lamp.id];
        match r {
            Ok(()) => {
                op.record(&mut s["last_sent"]);
                s["sent_at"] = json!(now());
                s["last_error"] = Value::Null;
                s["availability"] = json!("last_write_ok");
            }
            Err(error) => {
                s["last_error"] = json!(error);
                s["availability"] = json!("unavailable");
            }
        }
        s["attempted_at"] = json!(now());
        commit(&self.file)
    }
    pub fn device(&self, d: &Lamp) -> Value {
        let mut v = d.info();
        let s = &self.file["states"][&d.id];
        v["availability"] = json!(s["availability"].as_str().unwrap_or("unknown"));
        v["source_of_state"] = json!(if s["last_sent"].is_object() {
            "last_sent"
        } else {
            "unknown"
        });
        v["observed"] = Value::Null;
        for key in ["last_sent", "sent_at", "last_error", "attempted_at"] {
            v[key] = s[key].clone()
        }
        v
    }
    pub fn describe(&self, d: &Lamp) -> String {
        let s = self.device(d);
        let mut fields = vec![d.name.clone(), format!("{} · {}", d.mac, d.profile)];
        let a = match s["availability"].as_str() {
            Some("last_write_ok") => "Последняя запись прошла",
            Some("unavailable") => "Недоступен при последней попытке",
            _ => "Доступность неизвестна",
        };
        fields.push(a.into());
        if let Some(e) = s["last_error"].as_str() {
            fields.push(e.to_string())
        }
        let last = &s["last_sent"];
        if last.is_object() {
            let mut ops = vec![];
            if let Some(on) = last["power"].as_bool() {
                ops.push(if on {
                    "вкл".into()
                } else {
                    "выкл".into()
                })
            }
            if let Some(l) = last["brightness"].as_u64() {
                ops.push(format!("{l}%"))
            }
            if let Some(c) = last["color"].as_str() {
                ops.push(c.to_string())
            }
            for (k, name) in [("mode", "эффект"), ("speed", "скорость")] {
                if let Some(n) = last[k].as_u64() {
                    ops.push(format!("{name} {n}"))
                }
            }
            fields.push(format!("Отправлено — {}", ops.join(", ")))
        } else {
            fields.push("Нет сведений об отправленных командах".into())
        }
        fields.push("Физическое состояние не считывается".into());
        fields.join("\n")
    }
}
