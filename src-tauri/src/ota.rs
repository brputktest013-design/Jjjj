//! Обновление страницы без пересборки APK.
//! Загрузчик (loader.html) берёт страницу из кэша обновления, а если его нет, то встроенную app.html.
//! В фоне ota_update сверяет контрольную сумму из version.json и скачивает новую страницу.

use std::path::PathBuf;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, State};

use crate::net::Net;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

fn sha(b: &[u8]) -> String {
    hex(Sha256::digest(b).as_slice())
}

fn dir(app: &AppHandle) -> Result<PathBuf, String> {
    let d = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

#[derive(Serialize)]
pub struct Cached {
    sha256: String,
    html: String,
}

/// Скачанная ранее страница. Подходит только если она скачана для этой же сборки APK (bundle) и не повреждена.
#[tauri::command]
pub async fn ota_cached(app: AppHandle, bundle: String) -> Result<Option<Cached>, String> {
    let d = dir(&app)?;
    let Ok(meta) = std::fs::read_to_string(d.join("ota.json")) else { return Ok(None) };
    let Ok(m) = serde_json::from_str::<serde_json::Value>(&meta) else { return Ok(None) };
    if m["bundle"].as_str() != Some(bundle.as_str()) {
        return Ok(None);
    }
    let Ok(bytes) = std::fs::read(d.join("app.html")) else { return Ok(None) };
    let h = sha(&bytes);
    if m["sha256"].as_str() != Some(h.as_str()) {
        return Ok(None);
    }
    let Ok(html) = String::from_utf8(bytes) else { return Ok(None) };
    Ok(Some(Cached { sha256: h, html }))
}

/// Проверить version.json и при отличии контрольной суммы скачать app.html. true = скачана новая версия.
#[tauri::command]
pub async fn ota_update(
    app: AppHandle,
    net: State<'_, Net>,
    bundle: String,
    current: String,
    bases: Vec<String>,
) -> Result<bool, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    let mut found: Option<(String, serde_json::Value)> = None;
    for base in &bases {
        let base = base.trim_end_matches('/').to_string();
        let url = format!("{}/version.json?t={}", base, stamp);
        if let Ok((200, b)) = net.fetch_ota(&url).await {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) {
                if v["sha256"].as_str().is_some() {
                    found = Some((base, v));
                    break;
                }
            }
        }
    }
    let Some((base, v)) = found else { return Ok(false) };
    let remote = v["sha256"].as_str().unwrap_or("").to_ascii_lowercase();
    if remote.len() != 64 || remote == current.to_ascii_lowercase() {
        return Ok(false);
    }

    let (status, bytes) = net.fetch_ota(&format!("{}/app.html?h={}", base, &remote[..12])).await?;
    if status != 200 {
        return Err(format!("app.html: {}", status));
    }
    if bytes.len() < 100_000 || String::from_utf8(bytes.clone()).is_err() {
        return Err("страница обновления повреждена".into());
    }
    let got = sha(&bytes);
    if got != remote {
        return Err("контрольная сумма не совпала".into());
    }

    let d = dir(&app)?;
    std::fs::write(d.join("app.html"), &bytes).map_err(|e| e.to_string())?;
    let meta = serde_json::json!({ "bundle": bundle, "sha256": got });
    std::fs::write(d.join("ota.json"), meta.to_string()).map_err(|e| e.to_string())?;
    Ok(true)
}
