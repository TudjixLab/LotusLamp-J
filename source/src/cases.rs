use crate::{commands::voice, devices, discovery, protocol::Op};
use serde_json::{Value, json};

#[test]
fn archived_frames() {
    use Op::*;
    for (op, hex) in [
        (Power(true), "7E0704FF00010201EF"),
        (Power(false), "7E07040000000201EF"),
        (Level(1), "7E04010101FF0201EF"),
        (Level(100), "7E04016401FF0201EF"),
        (Rgb(0x0012fe), "7E0705030012FE10EF"),
        (Rgb(0xffffff), "7E070503FFFFFF10EF"),
        (Mode(212), "7E0503D406FFFF00EF"),
        (Speed(100), "7E040264FFFFFF00EF"),
    ] {
        assert_eq!(op.frame(), hex)
    }
    for (k, v) in [
        ("mode", 213),
        ("speed", 101),
        ("brightness", 0),
        ("brightness", 101),
    ] {
        assert!(Op::number(k, v).is_err())
    }
    let mut s = Value::Null;
    Level(77).record(&mut s);
    Mode(4).record(&mut s);
    Rgb(0x1234).record(&mut s);
    assert_eq!(s, json!({"brightness":77,"color":"#001234"}))
}
fn lamps() -> Vec<devices::Lamp> {
    let m: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
    devices::parse(m["settings"][0]["default"].as_array().unwrap(), &[]).unwrap()
}
#[test]
fn exact_voice_destinations() {
    use Op::*;
    let lamps = lamps();
    for (text, which, ops) in [
        ("Включи гирлянду", "53", vec![Power(true)]),
        ("Выключи торшер", "09", vec![Power(false)]),
        ("Сделай гирлянду красной", "53", vec![Rgb(0xff0000)]),
        ("Сделай торшер синим", "09", vec![Rgb(255)]),
        ("Яркость гирлянды 50 процентов", "53", vec![Level(50)]),
        (
            "Включи торшер и сделай его зелёным",
            "09",
            vec![Power(true), Rgb(0xff00)],
        ),
        ("Выключи всё освещение", "5309", vec![Power(false)]),
        ("Сделай обе лампы белыми", "5309", vec![Rgb(0xffffff)]),
        (
            "лотус ламп, установи яркость торшера на пятьдесят процентов",
            "09",
            vec![Level(50)],
        ),
        (
            "сделай гирлянду синей и яркость 30%",
            "53",
            vec![Rgb(255), Level(30)],
        ),
    ] {
        let plan = voice(text, &lamps)
            .unwrap_or_else(|| panic!("{text}"))
            .unwrap();
        assert_eq!(
            plan.iter()
                .map(|(d, _)| d.profile.as_str())
                .collect::<String>(),
            which
        );
        assert!(plan.iter().all(|(_, v)| v == &ops))
    }
    for text in [
        "выключи всё",
        "сделай прогноз погоды",
        "переведи включи гирлянду",
        "включи песню про торшер",
        "включи торшер и музыку",
        "включи свет",
        "объясни яркость гирлянды 50 процентов",
        "включи гирлянду на ёлке",
        "не выключи торшер",
        "включи гирлянду красной ночью",
    ] {
        assert!(voice(text, &lamps).is_none(), "{text}")
    }
}
#[test]
fn registry_and_scan() {
    let row = json!({"name":"Лампа","aliases":"Лента, синяя лента","mac":"ba:11:22:33:44:55","profile":"09"});
    let a = devices::parse(std::slice::from_ref(&row), &[]).unwrap();
    assert!(voice("включи синюю ленту", &a).unwrap().is_ok());
    assert!(devices::parse(std::slice::from_ref(&row), std::slice::from_ref(&row)).is_err());
    assert!(devices::address("00:00:00:00:00:00").is_err());
    let log = "FOUND BA:11:22:33:44:55 MELK-OC21    09\nFOUND BA:11:22:33:44:55 MELK-OC21 09\nFOUND AA:01:02:03:04:05 NotALamp\n";
    assert!(discovery::parse(log).is_err());
    let results = discovery::parse(&format!("{log}SCAN 0 3\n")).unwrap();
    assert_eq!(
        results,
        vec![("BA:11:22:33:44:55".to_string(), "MELK-OC21 09".into())]
    );
}
