use crate::{
    Res, ble,
    commands::Plan,
    state::{Shared, now},
};
use jarvis_plugin_sdk::{Value, json, process::HostLink};
use std::time::Duration;
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::{sleep, timeout},
};
pub enum Work {
    Lights(Plan),
    Scan,
}
pub struct Ticket(pub u64, oneshot::Receiver<Value>);
struct Job {
    num: u64,
    work: Work,
    voice: bool,
    done: oneshot::Sender<Value>,
}
pub struct Queue {
    pub data: Shared,
    tx: mpsc::Sender<Job>,
    task: JoinHandle<()>,
}
impl Ticket {
    pub async fn wait(self, seconds: u64) -> Res<Value> {
        match timeout(Duration::from_secs(seconds), self.1).await {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(_)) => Err("Очередь остановлена".into()),
            Err(_) => Ok(
                json!({"status":"pending","ticket":self.0,"message":format!("Операция №{} ещё выполняется. Результат появится в последних операциях.",self.0)}),
            ),
        }
    }
}
impl Queue {
    pub fn start(data: Shared, host: HostLink) -> Self {
        let (tx, rx) = mpsc::channel(8);
        let task = tokio::spawn(worker(data.clone(), rx, host));
        Self { tx, data, task }
    }
    pub fn stop(&self) {
        self.task.abort()
    }
    pub fn push(&self, work: Work, voice: bool) -> Res<Ticket> {
        let mut s = self.data.lock().unwrap();
        if !s.warning.is_empty() {
            return Err(s.warning.clone());
        }
        let num = s.seq + 1;
        let (done, rx) = oneshot::channel();
        self.tx
            .try_send(Job {
                num,
                work,
                voice: voice && s.speak,
                done,
            })
            .map_err(|_| "Очередь Bluetooth занята. Повторите позже")?;
        s.seq = num;
        s.pending += 1;
        Ok(Ticket(num, rx))
    }
}
async fn worker(data: Shared, mut rx: mpsc::Receiver<Job>, host: HostLink) {
    while let Some(job) = rx.recv().await {
        let mut report = match job.work {
            Work::Scan => {
                data.lock().unwrap().found.clear();
                match ble::scan().await {
                    Ok(found) => {
                        let result: Vec<_> = found
                            .iter()
                            .enumerate()
                            .map(|(i, (_, name))| json!({"index":i+1,"model":name}))
                            .collect();
                        data.lock().unwrap().found = found;
                        json!({"status":"scanned","devices":result,"message":format!("Найдено совместимых устройств — {}",result.len())})
                    }
                    Err(err) => json!({"status":"failed","message":err}),
                }
            }
            Work::Lights(plan) => run_plan(&data, plan).await,
        };
        report["ticket"] = json!(job.num);
        report["time"] = json!(now());
        {
            let mut s = data.lock().unwrap();
            s.pending -= 1;
            s.history.push_front(report.clone());
            s.history.truncate(16);
        }
        let msg = report["message"].as_str().unwrap_or("").to_string();
        eprintln!("LotusLamp G #{} {msg}", job.num);
        let _ = job.done.send(report);
        if job.voice {
            tokio::spawn(say(host.clone(), msg));
        }
    }
}
async fn run_plan(data: &Shared, plan: Plan) -> Value {
    let mut details = vec![];
    let mut failures = vec![];
    let mut written = 0;
    for (d, ops) in plan {
        let mut count = 0;
        let mut error = None;
        for op in ops {
            let valid = {
                let s = data.lock().unwrap();
                s.warning.is_empty()
                    && s.lamps
                        .iter()
                        .any(|a| a.id == d.id && a.profile == d.profile && a.name == d.name)
            };
            if !valid {
                error = Some("Настройки изменились".to_string());
                break;
            }
            let result = ble::send(&d, op).await;
            let save = data.lock().unwrap().mark(&d, op, &result);
            if result.is_ok() {
                count += 1;
                written += 1
            }
            if let Err(e) = save {
                error = Some(e);
                break;
            }
            if let Err(e) = result {
                error = Some(e);
                break;
            }
        }
        if let Some(ref e) = error {
            failures.push(format!("{} — {}", d.name, e))
        }
        details.push(json!({"id":d.id,"writes":count,"error":error}));
    }
    let (status, msg) = if failures.is_empty() {
        ("sent", "Команды переданы по Bluetooth.".to_owned())
    } else {
        let rest = failures.len() - 1;
        let mut m = failures.remove(0);
        if rest > 0 {
            m += &format!(". Ещё ошибок — {rest}")
        }
        if written > 0 {
            m = format!("Выполнено частично. {m}")
        }
        (if written > 0 { "partial" } else { "failed" }, m)
    };
    json!({"status":status,"message":msg,"results":details,"physical_confirmed":false})
}
async fn say(host: HostLink, text: String) {
    let wait = Duration::from_millis(650);
    for _ in 0..15 {
        match host.call("dialog.active", json!({}), wait).await {
            Ok(Value::Bool(true)) => {
                sleep(wait).await;
                continue;
            }
            Ok(Value::Bool(false)) => {}
            _ => {
                eprintln!("Не удалось проверить занятость диалога");
                return;
            }
        }
        sleep(Duration::from_millis(300)).await;
        if let Err(e) = host
            .call("say", json!({"text":text}), Duration::from_secs(2))
            .await
        {
            eprintln!("Озвучка недоступна: {e}")
        }
        return;
    }
    eprintln!("Озвучка пропущена во время активного диалога")
}
