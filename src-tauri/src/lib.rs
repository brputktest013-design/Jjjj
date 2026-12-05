mod net;
mod ota;

use serde::Serialize;
use tauri::State;

#[derive(Serialize)]
struct HttpReply {
    status: u16,
    text: String,
}

/// Запрос к серверу Gramcord. Разрешены только gramcord.online и www.gramcord.online по https.
#[tauri::command]
async fn gc_http(
    net: State<'_, net::Net>,
    url: String,
    method: String,
    body: Option<String>,
) -> Result<HttpReply, String> {
    let (status, text) = net.request(&url, &method, body.unwrap_or_default()).await?;
    Ok(HttpReply { status, text })
}

/// Открыть ссылку во внешнем приложении.
#[tauri::command]
fn gc_open(app: tauri::AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let ok = ["https://", "http://", "tg://", "mailto:"]
        .iter()
        .any(|p| url.starts_with(p));
    if !ok {
        return Err("недопустимая ссылка".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

const BRIDGE: &str = include_str!("bridge.js");

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(net::Net::new())
        .invoke_handler(tauri::generate_handler![gc_http, gc_open, ota::ota_cached, ota::ota_update])
        .setup(|app| {
            tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::default())
                .initialization_script(BRIDGE)
                .use_https_scheme(true)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("ошибка запуска Gramcord");
}
