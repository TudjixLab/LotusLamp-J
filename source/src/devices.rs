use crate::{
    Res,
    protocol::{Op, color, norm},
};
use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub struct Lamp {
    pub id: String,
    pub name: String,
    pub mac: String,
    pub profile: String,
    pub names: Vec<String>,
    pub rgb: Op,
    pub level: Op,
    pub scanned: bool,
}
pub fn address(s: &str) -> Res<String> {
    let s = s.trim().to_ascii_uppercase().replace('-', ":");
    if s.len() == 17
        && s.split(':').count() == 6
        && s.split(':')
            .all(|x| x.len() == 2 && x.bytes().all(|b| b.is_ascii_hexdigit()))
        && s != "00:00:00:00:00:00"
        && s != "FF:FF:FF:FF:FF:FF"
    {
        Ok(s)
    } else {
        Err("Проверьте MAC-адрес. Нужно шесть пар цифр и букв A–F через двоеточие".into())
    }
}
pub fn id(mac: &str) -> String {
    format!("oc21_{}", mac.replace(':', "").to_ascii_lowercase())
}
fn forms(name: &str) -> Res<Vec<String>> {
    let n = norm(name);
    if n.is_empty()
        || n.chars().count() > 40
        || n.split_whitespace().count() > 5
        || !n
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-'))
        || matches!(
            n.as_str(),
            "все"
                | "обе"
                | "все освещение"
                | "весь свет"
                | "все лампы"
                | "обе лампы"
                | "all"
                | "все светильники"
                | "весь дом"
                | "его"
                | "ее"
                | "их"
        )
    {
        return Err(
            "Дайте светильнику отдельное имя от 1 до 40 букв, цифр, пробелов или дефисов".into(),
        );
    }
    let mut out = vec![n.clone()];
    for i in 0..4 {
        let mut words = vec![];
        let mut change = true;
        for w in n.split_whitespace() {
            let mut word = w.to_string();
            if change {
                change = false;
                for (from, to) in [
                    ("ая", ["ую", "ой", "ой", "ой"]),
                    ("яя", ["юю", "ей", "ей", "ей"]),
                    ("ый", ["ый", "ого", "ому", "ым"]),
                    ("ий", ["ий", "его", "ему", "им"]),
                    ("ой", ["ой", "ого", "ому", "ым"]),
                    ("ка", ["ку", "ки", "ке", "кой"]),
                    ("га", ["гу", "ги", "ге", "гой"]),
                    ("ча", ["чу", "чи", "че", "чей"]),
                    ("а", ["у", "ы", "е", "ой"]),
                    ("я", ["ю", "и", "е", "ей"]),
                    ("ь", ["ь", "я", "ю", "ем"]),
                    ("й", ["й", "я", "ю", "ем"]),
                    ("ок", ["ок", "ка", "ку", "ком"]),
                ] {
                    if let Some(base) = w.strip_suffix(from).filter(|s| !s.is_empty()) {
                        word = format!("{}{}", base, to[i]);
                        change = matches!(from, "ая" | "яя" | "ый" | "ий" | "ой");
                        break;
                    }
                }
                if word == w && !change && w.ends_with(|c| "бвгджзклмнпрстфхцчшщ".contains(c))
                {
                    word.push_str(["", "а", "у", "ом"][i])
                }
            }
            words.push(word);
        }
        out.push(words.join(" "));
    }
    Ok(out)
}
pub fn parse(rows: &[Value], extra: &[Value]) -> Res<Vec<Lamp>> {
    let mut lamps: Vec<Lamp> = Vec::new();
    for (i, r) in rows.iter().chain(extra).enumerate() {
        let mac = address(r["mac"].as_str().unwrap_or(""))?;
        let profile = r["profile"].as_str().unwrap_or("");
        if !matches!(profile, "09" | "53") {
            return Err("Профиль должен быть 53 или 09".into());
        }
        let name = r["name"].as_str().unwrap_or("").trim().to_string();
        let mut names = forms(&name)?;
        let aliases = r["aliases"].as_str().unwrap_or("");
        if aliases.len() > 500 {
            return Err("Слишком длинный список голосовых имён".into());
        }
        for a in aliases.split([',', ';']).filter(|x| !x.trim().is_empty()) {
            names.extend(forms(a)?)
        }
        names.sort();
        names.dedup();
        if lamps.iter().any(|d| d.mac == mac) {
            return Err("MAC-адрес повторяется".into());
        }
        if lamps
            .iter()
            .any(|d| d.names.iter().any(|n| names.contains(n)))
        {
            return Err(format!("Повторяется имя или псевдоним у «{name}»"));
        }
        let level = match r.get("level") {
            None => 70,
            Some(v) => v
                .as_f64()
                .filter(|x| x.fract() == 0.0)
                .map(|x| x as u64)
                .unwrap_or(0),
        };
        lamps.push(Lamp {
            id: id(&mac),
            mac,
            profile: profile.into(),
            name,
            names,
            level: Op::number("brightness", level)?,
            rgb: color(r["color"].as_str().unwrap_or("белый"))?,
            scanned: i >= rows.len(),
        });
    }
    if lamps.len() > 32 {
        return Err("Поддерживается до 32 светильников".into());
    }
    Ok(lamps)
}
impl Lamp {
    pub fn info(&self) -> Value {
        json!({"id":self.id,"name":self.name,"profile":self.profile,"source":if self.scanned{"scan"}else{"settings"}})
    }
    pub fn matches(&self, v: &str) -> bool {
        self.id == v || self.names.contains(&norm(v))
    }
    pub fn code(&self) -> String {
        self.mac.replace(':', "").to_ascii_lowercase()
    }
}
