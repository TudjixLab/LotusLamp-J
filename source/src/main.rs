mod ble;
mod commands;
mod devices;
mod discovery;
mod panel;
mod protocol;
mod queue;
mod state;
mod tools;

use jarvis_plugin_sdk::{Map, Plugin, Response, Value, json, process};
use queue::{Queue, Work};
use std::sync::{Arc, Mutex};
type Res<T> = Result<T, String>;
struct App {
    q: Queue,
    _lock: std::fs::File,
}

impl App {
    fn voice(&self, p: &Value, explicit: bool) -> Value {
        let text = if explicit {
            p["text"].as_str()
        } else {
            p.as_str()
        }
        .unwrap_or("");
        let parsed = {
            let s = self.q.data.lock().unwrap();
            commands::voice(text, &s.lamps)
        };
        let Some(plan) = parsed else {
            return if explicit {
                json!({"status":"declined"})
            } else {
                Value::Null
            };
        };
        let reply = plan.and_then(|plan| self.q.push(Work::Lights(plan), true));
        let answer = reply.err().unwrap_or_default();
        if explicit {
            json!({"status":if answer.is_empty(){"handled"}else{"failed"},"answer":answer})
        } else {
            json!({"handled":true,"answer":answer})
        }
    }
}
impl Plugin for App {
    fn tools(&self) -> Vec<Value> {
        tools::schema()
    }
    fn configure(&self, settings: Map<String, Value>) {
        let mut s = self.q.data.lock().unwrap();
        if let Err(e) = s.configure(&settings) {
            eprintln!("Настройки LotusLamp отклонены: {e}");
            s.warning = format!("Проверьте настройки. {e}");
        }
    }
    fn stop(&self) {
        self.q.stop()
    }
    fn request(&self, method: &str, p: Value) -> Response<'_> {
        let method = method.to_string();
        Box::pin(async move {
            match method.as_str() {
                "command" => Ok(self.voice(&p, false)),
                "voice.command" => Ok(self.voice(&p, true)),
                "tool" => self.q.tool(&p).await,
                "panel.action" => self
                    .q
                    .panel(&p)
                    .await
                    .or_else(|e| Ok(json!({"message":e.chars().take(500).collect::<String>()}))),
                _ => Ok(Value::Null),
            }
        })
    }
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    process::serve_rpc(|init, host| {
        let lock = ble::lock()?;
        let data = Arc::new(Mutex::new(state::State::load(&init.settings)?));
        Ok(Box::new(App {
            q: Queue::start(data, host),
            _lock: lock,
        }))
    })
    .await
}
#[cfg(test)]
mod cases;
