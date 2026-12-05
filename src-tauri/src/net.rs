//! Сеть: reqwest + rustls со своим DNS.
//! Порядок определения адреса: DoH (Cloudflare, Google) -> системный DNS -> последний известный IP.
//! Сертификат всегда проверяется по имени домена, даже если адрес взят из запасного списка.

use std::collections::HashMap;
use std::error::Error as StdError;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// Последний известный адрес сервера. Если хостинг сменит IP, обновите здесь (или оставьте: он нужен только как запасной).
const PINNED: &[(&str, &str)] = &[
    ("gramcord.online", "31.31.196.239"),
    ("www.gramcord.online", "31.31.196.239"),
];

/// Домены, к которым приложению разрешено ходить через gc_http.
const ALLOWED_HOSTS: &[&str] = &["gramcord.online", "www.gramcord.online"];

fn allow_gc(h: &str) -> bool {
    ALLOWED_HOSTS.contains(&h)
}

fn allow_ota(h: &str) -> bool {
    ALLOWED_HOSTS.contains(&h) || h.ends_with(".github.io")
}

fn good_ip(ip: &IpAddr) -> bool {
    !(ip.is_unspecified() || ip.is_loopback() || ip.is_multicast())
}

#[derive(Clone)]
pub struct DohResolver {
    cache: Arc<Mutex<HashMap<String, (Instant, Vec<IpAddr>)>>>,
    http: reqwest::Client,
}

impl DohResolver {
    pub fn new() -> Self {
        // отдельный клиент: адреса 1.1.1.1 и 8.8.8.8 заданы IP-шниками, DNS им не нужен
        let http = reqwest::Client::builder()
            .use_rustls_tls()
            .timeout(Duration::from_secs(3))
            .build()
            .expect("doh client");
        Self { cache: Arc::new(Mutex::new(HashMap::new())), http }
    }

    async fn doh(&self, host: &str) -> Vec<IpAddr> {
        for base in ["https://1.1.1.1/dns-query", "https://8.8.8.8/resolve"] {
            let sent = self
                .http
                .get(base)
                .query(&[("name", host), ("type", "A")])
                .header("accept", "application/dns-json")
                .send()
                .await;
            let Ok(resp) = sent else { continue };
            let Ok(txt) = resp.text().await else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else { continue };
            let ips: Vec<IpAddr> = v["Answer"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter(|x| x["type"].as_i64() == Some(1))
                        .filter_map(|x| x["data"].as_str()?.parse::<IpAddr>().ok())
                        .filter(good_ip)
                        .collect()
                })
                .unwrap_or_default();
            if !ips.is_empty() {
                return ips;
            }
        }
        Vec::new()
    }

    async fn system(host: &str) -> Vec<IpAddr> {
        match tokio::time::timeout(Duration::from_secs(4), tokio::net::lookup_host((host, 0u16))).await {
            Ok(Ok(it)) => it.map(|a| a.ip()).filter(good_ip).collect(),
            _ => Vec::new(),
        }
    }

    pub async fn lookup(&self, host: &str) -> Vec<IpAddr> {
        let key = host.to_ascii_lowercase();
        {
            let cache = self.cache.lock().unwrap();
            if let Some((t, v)) = cache.get(&key) {
                if t.elapsed() < Duration::from_secs(300) && !v.is_empty() {
                    return v.clone();
                }
            }
        }
        let mut ips = self.doh(&key).await;
        if ips.is_empty() {
            ips = Self::system(&key).await;
        }
        if !ips.is_empty() {
            self.cache.lock().unwrap().insert(key, (Instant::now(), ips.clone()));
            return ips;
        }
        // запасной адрес не кэшируем: при следующем запросе снова попробуем настоящий DNS
        PINNED
            .iter()
            .filter(|p| p.0 == key)
            .filter_map(|p| p.1.parse::<IpAddr>().ok())
            .collect()
    }
}

impl Resolve for DohResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let this = self.clone();
        Box::pin(async move {
            let ips = this.lookup(name.as_str()).await;
            if ips.is_empty() {
                let err: Box<dyn StdError + Send + Sync> =
                    format!("dns: нет адреса для {}", name.as_str()).into();
                return Err(err);
            }
            let addrs: Addrs = Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addrs)
        })
    }
}

/// Короткая причина ошибки: страница показывает только первые ~60 символов.
fn short(e: &reqwest::Error) -> String {
    let mut deepest = e.to_string();
    let mut cur: Option<&(dyn StdError + 'static)> = e.source();
    while let Some(x) = cur {
        deepest = x.to_string();
        cur = x.source();
    }
    let low = deepest.to_lowercase();
    let kind = if e.is_timeout() {
        "таймаут"
    } else if low.contains("dns") {
        "dns"
    } else if low.contains("certificate") || low.contains("tls") || low.contains("handshake") {
        "tls"
    } else if e.is_connect() {
        "соединение"
    } else {
        "сеть"
    };
    let tail: String = deepest.chars().take(38).collect();
    format!("{}: {}", kind, tail)
}

pub struct Net {
    client: reqwest::Client,
}

impl Net {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .use_rustls_tls()
            .dns_resolver(Arc::new(DohResolver::new()))
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(40))
            .user_agent("Gramcord-Android/1.0")
            .build()
            .expect("http client");
        Self { client }
    }

    /// Общая отправка запроса. allow решает, к каким хостам можно ходить.
    async fn send(
        &self,
        url: &str,
        method: &str,
        body: String,
        allow: fn(&str) -> bool,
    ) -> Result<(u16, Vec<u8>), String> {
        let u = reqwest::Url::parse(url).map_err(|e| e.to_string())?;
        let host_ok = u.host_str().map(|h| allow(h)).unwrap_or(false);
        if u.scheme() != "https" || !host_ok {
            return Err("адрес не разрешён".into());
        }
        let m = reqwest::Method::from_bytes(method.to_ascii_uppercase().as_bytes())
            .map_err(|e| e.to_string())?;
        let has_body = !body.is_empty() && m != reqwest::Method::GET && m != reqwest::Method::HEAD;
        let mut rb = self.client.request(m, u);
        if has_body {
            let ct = if body.trim_start().starts_with(['{', '[']) {
                "application/json"
            } else {
                "text/plain; charset=utf-8"
            };
            rb = rb.header("Content-Type", ct).body(body);
        }
        let resp = rb.send().await.map_err(|e| short(&e))?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(|e| short(&e))?;
        Ok((status, bytes.to_vec()))
    }

    /// Запрос к серверу Gramcord (только gramcord.online).
    pub async fn request(&self, url: &str, method: &str, body: String) -> Result<(u16, String), String> {
        let (s, b) = self
            .send(url, method, body, allow_gc)
            .await?;
        Ok((s, String::from_utf8_lossy(&b).into_owned()))
    }

    /// Скачивание обновления страницы: gramcord.online или GitHub Pages (*.github.io).
    pub async fn fetch_ota(&self, url: &str) -> Result<(u16, Vec<u8>), String> {
        self.send(url, "GET", String::new(), allow_ota).await
    }
}
