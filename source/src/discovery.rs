use crate::{Res, devices::address};
pub fn parse(log: &str) -> Res<Vec<(String, String)>> {
    let mut lamps: Vec<(String, String)> = vec![];
    let mut complete = false;
    for line in log.lines() {
        let tokens: Vec<_> = line.split_ascii_whitespace().collect();
        match tokens.as_slice() {
            ["SCAN", "0", n] if n.parse::<u32>().is_ok() => complete = true,
            ["FOUND", mac, "MELK-OC21", suffix @ ..] if suffix.len() <= 1 => {
                if suffix.first().is_some_and(|s| {
                    s.len() > 12
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                }) {
                    continue;
                }
                if let Ok(addr) = address(mac)
                    && lamps.len() < 64
                    && !lamps.iter().any(|d| d.0 == addr)
                {
                    lamps.push((addr, tokens[2..].join(" ")))
                }
            }
            _ => {}
        }
    }
    if !complete {
        return Err("Поиск BSA не завершён".into());
    }
    Ok(lamps)
}
