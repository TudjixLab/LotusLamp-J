use crate::{Res, devices::Lamp, protocol::Op};
use std::{
    fs::{self, File, Permissions},
    os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    time::{sleep, timeout},
};

fn server() -> Res<u32> {
    let meta =
        fs::symlink_metadata("/tmp/bt-daemon-socket").map_err(|_| "Нет сокета Bluetooth BSA")?;
    if !meta.file_type().is_socket() {
        return Err("Неверный тип сокета BSA".into());
    }
    for path in [
        "/system/workdir/lib/libbsa.so",
        "/lib/ld-linux-armhf.so.3",
        "/lib/libpthread.so.0",
    ] {
        if !std::path::Path::new(path).is_file() {
            return Err(format!("Нет системной библиотеки {path}"));
        }
    }
    for ent in fs::read_dir("/proc")
        .map_err(|_| "Нет доступа к списку процессов")?
        .flatten()
    {
        if let Ok(pid) = ent.file_name().to_string_lossy().parse::<u32>()
            && fs::read_to_string(ent.path().join("comm")).is_ok_and(|s| s.trim() == "bsa_server")
        {
            return Ok(pid);
        }
    }
    Err("Служба Bluetooth BSA не запущена".into())
}
fn helper(scan: bool) -> Res<PathBuf> {
    let root = std::env::current_dir().map_err(|_| "Нет каталога данных")?;
    let path = root.parent().ok_or("Нет папки плагина")?.join(if scan {
        "ble-scan"
    } else {
        "ble-client"
    });
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
        .map_err(|_| "Не найден драйвер BSA")?;
    let meta = file.metadata().map_err(|_| "Не прочитан драйвер")?;
    if !meta.is_file() || meta.len() != if scan { 70100 } else { 71260 } {
        return Err("Повреждён драйвер BSA".into());
    }
    if meta.permissions().mode() & 0o777 != 0o700 {
        file.set_permissions(Permissions::from_mode(0o700))
            .map_err(|_| "Не удалось выдать драйверу право на запуск")?;
    }
    Ok(path)
}
pub fn lock() -> Res<File> {
    let f = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open("ble.lock")
        .map_err(|_| "Не удалось создать блокировку Bluetooth")?;
    f.try_lock()
        .map_err(|_| "Другая копия LotusLamp G уже запущена")?;
    Ok(f)
}
async fn run(scan: bool, args: &[&str]) -> Res<(bool, String)> {
    let before = server()?;
    let path = helper(scan)?;
    // Загрузчик и LD_* нужны только ARM32-клиенту. Аргументы передаются отдельно от скрипта.
    let mut cmd = Command::new("/bin/sh");
    cmd.env_clear().env("PATH","/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin")
 .args(["-c",r#"export LD_LIBRARY_PATH=/system/workdir/lib LD_PRELOAD=/lib/libpthread.so.0 LD_BIND_NOW=1; exec "$@""#,"lotus-bsa"])
 .arg(path).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    // Убрать дочерний процесс и при внезапном завершении супервизором.
    let parent = std::process::id();
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::getppid() as u32 != parent {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|_| "Не запустился драйвер BSA")?;
    let mut out = child
        .stdout
        .take()
        .ok_or("Недоступен вывод драйвера")?
        .take(131073);
    let mut bytes = Vec::new();
    let done = timeout(Duration::from_secs(if scan { 18 } else { 45 }), async {
        out.read_to_end(&mut bytes).await?;
        if bytes.len() > 131072 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        child.wait().await
    })
    .await;
    let status = match done {
        Ok(Ok(s)) => s,
        err => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(if err.is_err() {
                "Истекло время операции Bluetooth"
            } else {
                "Сбой чтения драйвера"
            }
            .into());
        }
    };
    if server() != Ok(before) {
        return Err("Во время команды BSA перезапустился или стал недоступен".into());
    }
    Ok((
        status.success(),
        String::from_utf8_lossy(&bytes).into_owned(),
    ))
}
fn written(log: &str) -> bool {
    let conn = log.lines().find_map(|s| {
        s.strip_prefix("OPEN status=0 conn_id=")?
            .parse::<u16>()
            .ok()
    });
    conn.is_some_and(|id| {
        let done = format!("GATT WRITE COMPLETE: conn={id} status=0 (0x0000)");
        log.lines().any(|s| s == done)
    }) && log
        .lines()
        .any(|s| s == "WAITING FOR BLE DELIVERY: 3 seconds")
}
pub async fn send(lamp: &Lamp, op: Op) -> Res<()> {
    let hex = op.frame();
    for attempt in 0..2 {
        let (ok, s) = run(false, &[&lamp.mac, &hex, &lamp.profile]).await?;
        if ok && written(&s) {
            return Ok(());
        }
        if s.contains("GATT CONNECTION FAILED") && !s.contains("WRITE REQUEST=") {
            if attempt == 0 {
                sleep(Duration::from_millis(650)).await;
                continue;
            }
            return Err("Не удалось подключиться к светильнику".into());
        }
        return Err(if s.contains("GATT SEARCH FAILED") {
            "Не найдена характеристика FFF3. Проверьте профиль"
        } else if s.contains("REMOTE DISCONNECTED") {
            "Светильник разорвал соединение"
        } else if s.contains("WRITE REQUEST=") {
            "Запись или завершение сеанса GATT не подтверждены"
        } else if s.is_empty() {
            "Драйвер не дал ответа. Проверьте ARM32, загрузчик и BSA"
        } else {
            "Ошибка открытия подключения BSA"
        }
        .into());
    }
    Err("Нет соединения".into())
}
pub async fn scan() -> Res<Vec<(String, String)>> {
    let (ok, s) = run(true, &[]).await?;
    if !ok {
        return Err("Не удалось завершить поиск Bluetooth".into());
    }
    crate::discovery::parse(&s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_partial_ack() {
        for s in [
            "",
            "OPEN status=0 conn_id=1\nGATT WRITE COMPLETE: conn=1 status=0 (0x0000)",
            "OPEN status=0 conn_id=1\nGATT WRITE COMPLETE: conn=2 status=0 (0x0000)\nWAITING FOR BLE DELIVERY: 3 seconds",
            "GATT CONNECTION FAILED",
        ] {
            assert!(!written(s))
        }
    }
}
