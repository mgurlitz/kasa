use http_body_util::Full;
use hyper::body::Bytes;
use hyper::{body::Incoming, Method, Request, Response};
use hyper_util::rt::TokioIo;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;
use std::collections::{HashMap, HashSet};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use serde::{Serialize, Deserialize};

use crate::kasa_protocol;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceType {
    Plug,
    Bulb,
    Dimmer,
}

impl DeviceType {
    pub fn as_str(&self) -> &'static str {
        match self {
            DeviceType::Plug => "plug",
            DeviceType::Bulb => "bulb",
            DeviceType::Dimmer => "dimmer",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            DeviceType::Plug => "Plug",
            DeviceType::Bulb => "Bulb",
            DeviceType::Dimmer => "Dimmer",
        }
    }
}

async fn run_sunset_update(config: &DashboardConfig) -> bool {
    // Check if sway is active
    match crate::sway::check().await {
        Ok(is_active) => {
            if !is_active {
                eprintln!("[sunset-auto] Sway is not active");
                return false;
            }
        },
        Err(e) => {
            eprintln!("[sunset-auto] Error checking sway socket: {}", e);
            return false;
        }
    }

    eprintln!("[sunset-auto] Running auto update");

    // Get brightness and color_temp from auto module
    let (auto_brightness, color_temp) = crate::auto::run();

    // Check for manual override
    let override_val = *config.sunset_brightness_override.lock().await;
    let (brightness, use_override) = if let Some(ov) = override_val {
        eprintln!("[sunset-auto] Using manual override brightness: {}%", ov);
        (ov as f64 / 100.0, true)
    } else {
        (auto_brightness, false)
    };

    eprintln!("[sunset-auto] Brightness: {:.2}, Color temp: {}K", brightness, color_temp);

    let locked = config.locked_devices.lock().await;

    // Update all bulbs and dimmers
    for device in &config.devices {
        // Skip plugs - sunset only affects bulbs and dimmers
        if device.device_type == DeviceType::Plug {
            continue;
        }

        // Skip locked devices
        if locked.contains(&device.host) {
            eprintln!("[sunset-auto]   Skipping locked device '{}' at {}", device.name, device.host);
            continue;
        }

        match device.device_type {
            DeviceType::Bulb => {
                match tokio::net::TcpStream::connect(&device.host).await {
                    Ok(mut stream) => {
                        let target = if use_override {
                            // Override: only set brightness, keep other params neutral
                            crate::kasa_protocol::LightState {
                                brightness: Some((brightness * 100.0) as u32),
                                color_temp: None,
                                err_code: None,
                                hue: None,
                                mode: None,
                                on_off: None,
                                saturation: None,
                            }
                        } else {
                            crate::kasa_protocol::LightState {
                                brightness: Some((brightness * 100.0) as u32),
                                color_temp: Some(color_temp as u32),
                                err_code: Some(0),
                                hue: Some(0),
                                mode: Some("normal".to_string()),
                                on_off: Some(1),
                                saturation: Some(0),
                            }
                        };

                        // Try up to 3 times to set the state
                        for _ in 0..3 {
                            match crate::kasa_protocol::set_light_state(&mut stream, &target).await {
                                Ok(state) => {
                                    if state == target {
                                        eprintln!("[sunset-auto]   Success: bulb '{}' at {}", device.name, device.host);
                                        break;
                                    }
                                },
                                Err(e) => {
                                    eprintln!("[sunset-auto]   Error: bulb '{}' at {} - {}", device.name, device.host, e);
                                    break;
                                }
                            }
                        }

                        // Update cache
                        config.state_cache.lock().await.insert(
                            device.host.clone(),
                            DeviceState::Bulb {
                                is_on: true,
                                brightness: (brightness * 100.0) as u32
                            }
                        );
                    },
                    Err(e) => {
                        eprintln!("[sunset-auto]   Connection error: bulb '{}' at {} - {}", device.name, device.host, e);
                    }
                }
            },
            DeviceType::Dimmer => {
                let dimmer_brightness = (brightness * 100.0) as u8;
                match tokio::net::TcpStream::connect(&device.host).await {
                    Ok(mut stream) => {
                        match crate::magic_home::set_brightness(&mut stream, dimmer_brightness).await {
                            Ok(_) => {
                                eprintln!("[sunset-auto]   Success: dimmer '{}' at {} -> brightness {}", device.name, device.host, dimmer_brightness);
                                config.state_cache.lock().await.insert(
                                    device.host.clone(),
                                    DeviceState::Dimmer {
                                        is_on: true,
                                        brightness: dimmer_brightness as u32,
                                    }
                                );
                            },
                            Err(e) => {
                                eprintln!("[sunset-auto]   Error: dimmer '{}' at {} - {}", device.name, device.host, e);
                            }
                        }
                    },
                    Err(e) => {
                        eprintln!("[sunset-auto]   Connection error: dimmer '{}' at {} - {}", device.name, device.host, e);
                    }
                }
            },
            DeviceType::Plug => {},
        }
    }

    eprintln!("[sunset-auto] Auto update complete");
    true
}

#[derive(Clone, Debug)]
pub struct Device {
    pub name: String,
    pub host: String,
    pub device_type: DeviceType,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum DeviceState {
    Plug { is_on: bool },
    Bulb { is_on: bool, brightness: u32 },
    Dimmer { is_on: bool, brightness: u32 },
}

pub struct DashboardConfig {
    pub devices: Vec<Device>,
    pub state_cache: Arc<Mutex<HashMap<String, DeviceState>>>,
    pub sunset_enabled: Arc<Mutex<bool>>,
    pub sunset_task: Arc<Mutex<Option<JoinHandle<()>>>>,
    pub locked_devices: Arc<Mutex<HashSet<String>>>,
    pub selected_devices: Arc<Mutex<HashSet<String>>>,
    pub sunset_brightness_override: Arc<Mutex<Option<u32>>>,
}

impl DashboardConfig {
    pub fn new(bulbs: &str, plugs: &str, dimmers: &str) -> Self {
        let mut devices = Vec::new();

        // Parse plugs: "name=host:port,name2=host2:port2"
        if !plugs.is_empty() {
            for entry in plugs.split(',') {
                if let Some((name, host)) = entry.split_once('=') {
                    devices.push(Device {
                        name: name.trim().to_string(),
                        host: host.trim().to_string(),
                        device_type: DeviceType::Plug,
                    });
                }
            }
        }

        // Parse bulbs: "name=host:port,name2=host2:port2"
        if !bulbs.is_empty() {
            for entry in bulbs.split(',') {
                if let Some((name, host)) = entry.split_once('=') {
                    devices.push(Device {
                        name: name.trim().to_string(),
                        host: host.trim().to_string(),
                        device_type: DeviceType::Bulb,
                    });
                }
            }
        }

        // Parse dimmers: "name=host:port,name2=host2:port2"
        if !dimmers.is_empty() {
            for entry in dimmers.split(',') {
                if let Some((name, host)) = entry.split_once('=') {
                    devices.push(Device {
                        name: name.trim().to_string(),
                        host: host.trim().to_string(),
                        device_type: DeviceType::Dimmer,
                    });
                }
            }
        }

        DashboardConfig {
            devices,
            state_cache: Arc::new(Mutex::new(HashMap::new())),
            sunset_enabled: Arc::new(Mutex::new(false)),
            sunset_task: Arc::new(Mutex::new(None)),
            locked_devices: Arc::new(Mutex::new(HashSet::new())),
            selected_devices: Arc::new(Mutex::new(HashSet::new())),
            sunset_brightness_override: Arc::new(Mutex::new(None)),
        }
    }
}


async fn fetch_device_state(host: &str, device_type: &DeviceType) -> anyhow::Result<DeviceState> {
    match device_type {
        DeviceType::Plug => {
            let mut stream = tokio::net::TcpStream::connect(host).await?;
            let is_on = kasa_protocol::get_outlet_state(&mut stream).await?;
            Ok(DeviceState::Plug { is_on })
        },
        DeviceType::Bulb => {
            let mut stream = tokio::net::TcpStream::connect(host).await?;
            let light_state = kasa_protocol::get_light_state(&mut stream).await?;
            let is_on = light_state.on_off.unwrap_or(0) == 1;
            let brightness = light_state.brightness.unwrap_or(0);
            Ok(DeviceState::Bulb { is_on, brightness })
        },
        DeviceType::Dimmer => {
            // Magic Home has no query protocol, return default state
            Ok(DeviceState::Dimmer { is_on: false, brightness: 0 })
        },
    }
}

async fn control_device(host: &str, device_type: &str, on: bool) -> anyhow::Result<()> {
    match device_type {
        "plug" => {
            let mut stream = tokio::net::TcpStream::connect(host).await?;
            kasa_protocol::set_outlet_state(&mut stream, on).await?;
        },
        "dimmer" => {
            let mut stream = tokio::net::TcpStream::connect(host).await?;
            crate::magic_home::set_on(&mut stream, on).await?;
        },
        _ => {
            // "bulb" or anything else defaults to bulb behavior
            let mut stream = tokio::net::TcpStream::connect(host).await?;
            kasa_protocol::set_light_state(&mut stream, &kasa_protocol::LightState {
                brightness: None,
                color_temp: None,
                err_code: None,
                hue: None,
                mode: None,
                on_off: Some(if on { 1 } else { 0 }),
                saturation: None,
            }).await?;
        },
    }

    Ok(())
}

async fn set_brightness_all(
    config: &DashboardConfig,
    brightness: u32,
) -> Result<(), String> {
    let mut errors = Vec::new();
    let selected = config.selected_devices.lock().await;
    let all_selected = selected.is_empty();

    eprintln!("[/set-brightness-all] Request: brightness={} for bulbs and dimmers (all_selected={})",
        brightness, all_selected);

    for device in &config.devices {
        // Skip plugs - brightness only affects bulbs and dimmers
        if device.device_type == DeviceType::Plug {
            eprintln!("[/set-brightness-all]   Skipping plug '{}'", device.name);
            continue;
        }

        // Skip unselected devices (unless no devices are selected, then affect all)
        if !all_selected && !selected.contains(&device.host) {
            eprintln!("[/set-brightness-all]   Skipping unselected device '{}'", device.name);
            continue;
        }

        match &device.device_type {
            DeviceType::Bulb => {
                match tokio::net::TcpStream::connect(&device.host).await {
                    Ok(mut stream) => {
                        let light_state = kasa_protocol::LightState {
                            brightness: Some(brightness),
                            color_temp: None,
                            err_code: None,
                            hue: None,
                            mode: None,
                            on_off: None,
                            saturation: None,
                        };

                        match kasa_protocol::set_light_state(&mut stream, &light_state).await {
                            Ok(_) => {
                                eprintln!("[/set-brightness-all]   Success: bulb '{}' at {} -> brightness {}",
                                    device.name, device.host, brightness);

                                // Update cache with new brightness, preserving on/off state
                                let is_on = if let Some(DeviceState::Bulb { is_on, .. }) =
                                    config.state_cache.lock().await.get(&device.host) {
                                    *is_on
                                } else {
                                    true // Assume on if not cached
                                };
                                config.state_cache.lock().await.insert(
                                    device.host.clone(),
                                    DeviceState::Bulb { is_on, brightness }
                                );
                            },
                            Err(e) => {
                                eprintln!("[/set-brightness-all]   Error: bulb '{}' at {} - {}",
                                    device.name, device.host, e);
                                errors.push(format!("{}: {}", device.name, e));
                            }
                        }
                    },
                    Err(e) => {
                        eprintln!("[/set-brightness-all]   Connection error: bulb '{}' at {} - {}",
                            device.name, device.host, e);
                        errors.push(format!("{}: connection failed", device.name));
                    }
                }
            },
            DeviceType::Dimmer => {
                match tokio::net::TcpStream::connect(&device.host).await {
                    Ok(mut stream) => {
                        match crate::magic_home::set_brightness(&mut stream, brightness as u8).await {
                            Ok(_) => {
                                eprintln!("[/set-brightness-all]   Success: dimmer '{}' at {} -> brightness {}",
                                    device.name, device.host, brightness);

                                let is_on = if let Some(DeviceState::Dimmer { is_on, .. }) =
                                    config.state_cache.lock().await.get(&device.host) {
                                    *is_on
                                } else {
                                    true
                                };
                                config.state_cache.lock().await.insert(
                                    device.host.clone(),
                                    DeviceState::Dimmer { is_on, brightness }
                                );
                            },
                            Err(e) => {
                                eprintln!("[/set-brightness-all]   Error: dimmer '{}' at {} - {}",
                                    device.name, device.host, e);
                                errors.push(format!("{}: {}", device.name, e));
                            }
                        }
                    },
                    Err(e) => {
                        eprintln!("[/set-brightness-all]   Connection error: dimmer '{}' at {} - {}",
                            device.name, device.host, e);
                        errors.push(format!("{}: connection failed", device.name));
                    }
                }
            },
            DeviceType::Plug => {},
        }
    }

    if errors.is_empty() {
        eprintln!("[/set-brightness-all] Complete: all devices succeeded");
        Ok(())
    } else {
        eprintln!("[/set-brightness-all] Complete: {} device(s) failed", errors.len());
        Err(format!("Errors: {}", errors.join(", ")))
    }
}

async fn set_color_all(
    config: &DashboardConfig,
    color_temp: u32,
    hue: u32,
    saturation: u32,
    brightness: u32,
) -> Result<(), String> {
    let mut errors = Vec::new();
    let selected = config.selected_devices.lock().await;
    let all_selected = selected.is_empty();

    eprintln!("[/set-color-all] Request: color_temp={}, hue={}, saturation={}, brightness={} for bulbs only (all_selected={})",
        color_temp, hue, saturation, brightness, all_selected);

    for device in &config.devices {
        // Skip plugs and dimmers - color only affects bulbs
        if device.device_type != DeviceType::Bulb {
            eprintln!("[/set-color-all]   Skipping {} '{}'", device.device_type.as_str(), device.name);
            continue;
        }

        // Skip unselected devices (unless no devices are selected, then affect all)
        if !all_selected && !selected.contains(&device.host) {
            eprintln!("[/set-color-all]   Skipping unselected device '{}'", device.name);
            continue;
        }

        match tokio::net::TcpStream::connect(&device.host).await {
            Ok(mut stream) => {
                let light_state = kasa_protocol::LightState {
                    brightness: Some(brightness),
                    color_temp: Some(color_temp),
                    err_code: Some(0),
                    hue: Some(hue),
                    mode: Some("normal".to_string()),
                    on_off: Some(1),
                    saturation: Some(saturation),
                };

                match kasa_protocol::set_light_state(&mut stream, &light_state).await {
                    Ok(_) => {
                        eprintln!("[/set-color-all]   Success: bulb '{}' at {} -> color_temp={}, hue={}, sat={}, brightness={}",
                            device.name, device.host, color_temp, hue, saturation, brightness);

                        // Update cache
                        config.state_cache.lock().await.insert(
                            device.host.clone(),
                            DeviceState::Bulb { is_on: true, brightness }
                        );
                    },
                    Err(e) => {
                        eprintln!("[/set-color-all]   Error: bulb '{}' at {} - {}",
                            device.name, device.host, e);
                        errors.push(format!("{}: {}", device.name, e));
                    }
                }
            },
            Err(e) => {
                eprintln!("[/set-color-all]   Connection error: bulb '{}' at {} - {}",
                    device.name, device.host, e);
                errors.push(format!("{}: connection failed", device.name));
            }
        }
    }

    if errors.is_empty() {
        eprintln!("[/set-color-all] Complete: all bulbs succeeded");
        Ok(())
    } else {
        eprintln!("[/set-color-all] Complete: {} bulb(s) failed", errors.len());
        Err(format!("Errors: {}", errors.join(", ")))
    }
}

fn urlencoding_decode(s: &str) -> String {
    let mut result = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let hex: String = chars.by_ref().take(2).collect();
            if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                result.push(byte as char);
            }
        } else if c == '+' {
            result.push(' ');
        } else {
            result.push(c);
        }
    }
    result
}

/// Serves the SPA shell for `/`. Prefers a runtime `frontend/dist/index.html`
/// (handy for `cargo run` after a local `npm run build`), then the assets
/// embedded at compile time, and finally falls back to the legacy inline
/// dashboard so `cargo run` works with no frontend build at all.
async fn serve_index() -> Response<Full<Bytes>> {
    if let Ok(bytes) = tokio::fs::read("frontend/dist/index.html").await {
        return Response::builder()
            .status(200)
            .header("Content-Type", "text/html; charset=utf-8")
            .header("Cache-Control", "no-store")
            .body(Full::new(Bytes::from(bytes)))
            .unwrap();
    }
    if let Some(asset) = crate::frontend::asset("index.html") {
        return Response::builder()
            .status(200)
            .header("Content-Type", asset.content_type)
            .header("Cache-Control", "no-store")
            .body(Full::new(Bytes::from(asset.bytes)))
            .unwrap();
    }
    Response::builder()
        .status(200)
        .header("Content-Type", "text/html; charset=utf-8")
        .body(Full::new(Bytes::from(
            "<!doctype html><meta charset=\"utf-8\"><title>Kasa Dashboard</title>\
             <body style=\"font-family:system-ui;padding:2rem;background:#1a1a2e;color:#eee\">\
             Frontend assets are missing. Build the Svelte app \
             (<code>cd frontend &amp;&amp; npm run build</code>) so <code>frontend/dist</code> exists.",
        )))
        .unwrap()
}

/// Serves `/assets/*` from a runtime dist dir if present, otherwise from the
/// compile-time embedded assets. Rejects path traversal.
async fn serve_frontend_asset(request_path: &str) -> Response<Full<Bytes>> {
    // request_path looks like "/assets/index-abc123.js"; the embedded/dist key
    // is the same string without the leading slash.
    let rel = request_path.trim_start_matches('/');
    let is_safe = !rel.is_empty()
        && std::path::Path::new(rel)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !is_safe {
        return not_found();
    }

    let runtime_path = std::path::PathBuf::from("frontend/dist").join(rel);
    if let Ok(bytes) = tokio::fs::read(&runtime_path).await {
        return Response::builder()
            .status(200)
            .header("Content-Type", crate::frontend::content_type_for_path(rel))
            .header("Cache-Control", "public, max-age=31536000, immutable")
            .body(Full::new(Bytes::from(bytes)))
            .unwrap();
    }

    if let Some(asset) = crate::frontend::asset(rel) {
        return Response::builder()
            .status(200)
            .header("Content-Type", asset.content_type)
            .header("Cache-Control", "public, max-age=31536000, immutable")
            .body(Full::new(Bytes::from(asset.bytes)))
            .unwrap();
    }

    not_found()
}

fn not_found() -> Response<Full<Bytes>> {
    Response::builder()
        .status(404)
        .body(Full::new(Bytes::from("Not found")))
        .unwrap()
}


// ---------------------------------------------------------------------------
// JSON API (/api/*) request/response types
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct StateView {
    is_on: bool,
    brightness: Option<u32>,
}

#[derive(Serialize)]
struct DeviceView {
    name: String,
    host: String,
    device_type: &'static str,
    state: Option<StateView>,
    locked: bool,
    selected: bool,
}

#[derive(Serialize)]
struct SunsetView {
    enabled: bool,
    #[serde(rename = "override")]
    override_val: Option<u32>,
}

#[derive(Deserialize)]
struct PowerReq {
    on: bool,
}

#[derive(Deserialize)]
struct BrightnessReq {
    value: u32,
}

#[derive(Deserialize)]
struct ColorReq {
    hue: u32,
    saturation: u32,
    brightness: u32,
    #[serde(default)]
    color_temp: u32,
}

#[derive(Deserialize)]
struct FlagReq {
    value: bool,
}

#[derive(Deserialize)]
struct SunsetReq {
    enabled: bool,
}

#[derive(Deserialize)]
struct OverrideReq {
    brightness: Option<u32>,
}

fn state_view(s: &DeviceState) -> StateView {
    match s {
        DeviceState::Plug { is_on } => StateView { is_on: *is_on, brightness: None },
        DeviceState::Bulb { is_on, brightness } => StateView { is_on: *is_on, brightness: Some(*brightness) },
        DeviceState::Dimmer { is_on, brightness } => StateView { is_on: *is_on, brightness: Some(*brightness) },
    }
}

fn json_response(status: u16, body: String) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("Content-Type", "application/json")
        .body(Full::new(Bytes::from(body)))
        .unwrap()
}

fn json_ok<T: Serialize>(value: &T) -> Response<Full<Bytes>> {
    match serde_json::to_string(value) {
        Ok(s) => json_response(200, s),
        Err(e) => api_error(500, &e.to_string()),
    }
}

fn no_content() -> Response<Full<Bytes>> {
    Response::builder().status(204).body(Full::new(Bytes::new())).unwrap()
}

fn api_error(status: u16, msg: &str) -> Response<Full<Bytes>> {
    json_response(status, serde_json::json!({ "error": msg }).to_string())
}

/// New on/off state for a device, preserving cached brightness.
async fn optimistic_onoff(config: &DashboardConfig, device: &Device, on: bool) -> DeviceState {
    match device.device_type {
        DeviceType::Plug => DeviceState::Plug { is_on: on },
        DeviceType::Dimmer => {
            let brightness = match config.state_cache.lock().await.get(&device.host) {
                Some(DeviceState::Dimmer { brightness, .. }) => *brightness,
                _ => 0,
            };
            DeviceState::Dimmer { is_on: on, brightness }
        }
        DeviceType::Bulb => {
            let brightness = match config.state_cache.lock().await.get(&device.host) {
                Some(DeviceState::Bulb { brightness, .. }) => *brightness,
                _ => 0,
            };
            DeviceState::Bulb { is_on: on, brightness }
        }
    }
}

fn parse_body<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, Response<Full<Bytes>>> {
    serde_json::from_slice(bytes).map_err(|e| api_error(400, &format!("invalid request body: {e}")))
}

/// Spawns the background sunset loop and records its handle.
fn spawn_sunset_task(config: Arc<DashboardConfig>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5 * 60)).await;
            if !*config.sunset_enabled.lock().await {
                eprintln!("[sunset-auto] Sunset disabled, stopping task");
                break;
            }
            if !run_sunset_update(&config).await {
                eprintln!("[sunset-auto] Update failed, disabling sunset mode");
                *config.sunset_enabled.lock().await = false;
                break;
            }
        }
    })
}

async fn handle_request(
    req: Request<Incoming>,
    config: Arc<DashboardConfig>,
) -> Result<Response<Full<Bytes>>, hyper::Error> {
    use http_body_util::BodyExt;

    let method = req.method().clone();
    let path = req.uri().path().to_string();

    match (&method, path.as_str()) {
        (&Method::GET, "/" | "/dashboard") => Ok(serve_index().await),
        (&Method::GET, p) if p.starts_with("/assets/") => Ok(serve_frontend_asset(p).await),

        (&Method::GET, "/api/devices") => {
            let cache = config.state_cache.lock().await;
            let locked = config.locked_devices.lock().await;
            let selected = config.selected_devices.lock().await;
            let views: Vec<DeviceView> = config
                .devices
                .iter()
                .map(|d| DeviceView {
                    name: d.name.clone(),
                    host: d.host.clone(),
                    device_type: d.device_type.as_str(),
                    state: cache.get(&d.host).map(state_view),
                    locked: locked.contains(&d.host),
                    selected: selected.contains(&d.host),
                })
                .collect();
            Ok(json_ok(&views))
        }

        (&Method::POST, "/api/power") => {
            let bytes = req.collect().await?.to_bytes();
            let PowerReq { on } = match parse_body(&bytes) {
                Ok(v) => v,
                Err(resp) => return Ok(resp),
            };
            let targets: Vec<Device> = {
                let selected = config.selected_devices.lock().await;
                let all = selected.is_empty();
                config
                    .devices
                    .iter()
                    .filter(|d| all || selected.contains(&d.host))
                    .cloned()
                    .collect()
            };
            let mut errors = Vec::new();
            for device in &targets {
                match control_device(&device.host, device.device_type.as_str(), on).await {
                    Ok(_) => {
                        let ns = optimistic_onoff(&config, device, on).await;
                        config.state_cache.lock().await.insert(device.host.clone(), ns);
                    }
                    Err(e) => errors.push(format!("{}: {}", device.name, e)),
                }
            }
            if errors.is_empty() {
                Ok(no_content())
            } else {
                Ok(api_error(500, &errors.join(", ")))
            }
        }

        (&Method::POST, "/api/brightness") => {
            let bytes = req.collect().await?.to_bytes();
            let BrightnessReq { value } = match parse_body(&bytes) {
                Ok(v) => v,
                Err(resp) => return Ok(resp),
            };
            match set_brightness_all(&config, value.clamp(1, 100)).await {
                Ok(_) => Ok(no_content()),
                Err(e) => Ok(api_error(500, &e)),
            }
        }

        (&Method::POST, "/api/color") => {
            let bytes = req.collect().await?.to_bytes();
            let ColorReq { hue, saturation, brightness, color_temp } = match parse_body(&bytes) {
                Ok(v) => v,
                Err(resp) => return Ok(resp),
            };
            match set_color_all(
                &config,
                color_temp,
                hue.clamp(0, 360),
                saturation.clamp(0, 100),
                brightness.clamp(1, 100),
            )
            .await
            {
                Ok(_) => Ok(no_content()),
                Err(e) => Ok(api_error(500, &e)),
            }
        }

        (&Method::GET, "/api/sunset") => {
            let enabled = *config.sunset_enabled.lock().await;
            let override_val = *config.sunset_brightness_override.lock().await;
            Ok(json_ok(&SunsetView { enabled, override_val }))
        }

        (&Method::POST, "/api/sunset") => {
            let bytes = req.collect().await?.to_bytes();
            let SunsetReq { enabled } = match parse_body(&bytes) {
                Ok(v) => v,
                Err(resp) => return Ok(resp),
            };
            if enabled {
                if !run_sunset_update(&config).await {
                    return Ok(api_error(503, "Sway not active or update failed"));
                }
                let handle = spawn_sunset_task(config.clone());
                *config.sunset_task.lock().await = Some(handle);
                *config.sunset_enabled.lock().await = true;
                Ok(no_content())
            } else {
                *config.sunset_enabled.lock().await = false;
                *config.sunset_brightness_override.lock().await = None;
                if let Some(handle) = config.sunset_task.lock().await.take() {
                    handle.abort();
                }
                Ok(no_content())
            }
        }

        (&Method::GET, "/api/sunset/timeline") => {
            Ok(json_ok(&crate::auto::get_timeline_data()))
        }

        (&Method::PUT, "/api/sunset/override") => {
            let bytes = req.collect().await?.to_bytes();
            let OverrideReq { brightness } = match parse_body(&bytes) {
                Ok(v) => v,
                Err(resp) => return Ok(resp),
            };
            match brightness {
                None => {
                    *config.sunset_brightness_override.lock().await = None;
                    Ok(json_ok(&SunsetView {
                        enabled: *config.sunset_enabled.lock().await,
                        override_val: None,
                    }))
                }
                Some(b) => {
                    let b = b.clamp(1, 100);
                    *config.sunset_brightness_override.lock().await = Some(b);
                    let c = config.clone();
                    tokio::spawn(async move {
                        run_sunset_update(&c).await;
                    });
                    Ok(json_ok(&SunsetView {
                        enabled: *config.sunset_enabled.lock().await,
                        override_val: Some(b),
                    }))
                }
            }
        }

        (&Method::POST, p) if p.starts_with("/api/devices/") => {
            let rest = &p["/api/devices/".len()..];
            let Some((host_enc, action)) = rest.rsplit_once('/') else {
                return Ok(api_error(404, "not found"));
            };
            let host = urlencoding_decode(host_enc);
            let Some(device) = config.devices.iter().find(|d| d.host == host).cloned() else {
                return Ok(api_error(404, "unknown device"));
            };
            match action {
                "power" => {
                    let bytes = req.collect().await?.to_bytes();
                    let PowerReq { on } = match parse_body(&bytes) {
                        Ok(v) => v,
                        Err(resp) => return Ok(resp),
                    };
                    match control_device(&device.host, device.device_type.as_str(), on).await {
                        Ok(_) => {
                            let ns = optimistic_onoff(&config, &device, on).await;
                            config.state_cache.lock().await.insert(device.host.clone(), ns);
                            Ok(no_content())
                        }
                        Err(e) => Ok(api_error(500, &e.to_string())),
                    }
                }
                "lock" => {
                    let bytes = req.collect().await?.to_bytes();
                    let FlagReq { value } = match parse_body(&bytes) {
                        Ok(v) => v,
                        Err(resp) => return Ok(resp),
                    };
                    let mut locked = config.locked_devices.lock().await;
                    if value {
                        locked.insert(device.host.clone());
                    } else {
                        locked.remove(&device.host);
                    }
                    Ok(json_ok(&serde_json::json!({ "locked": value })))
                }
                "select" => {
                    let bytes = req.collect().await?.to_bytes();
                    let FlagReq { value } = match parse_body(&bytes) {
                        Ok(v) => v,
                        Err(resp) => return Ok(resp),
                    };
                    let mut selected = config.selected_devices.lock().await;
                    if value {
                        selected.insert(device.host.clone());
                    } else {
                        selected.remove(&device.host);
                    }
                    Ok(json_ok(&serde_json::json!({ "selected": value })))
                }
                _ => Ok(api_error(404, "not found")),
            }
        }

        _ => Ok(api_error(404, "not found")),
    }
}

pub async fn run(port: u16, bulbs: &str, plugs: &str, dimmers: &str) -> anyhow::Result<()> {
    let config = Arc::new(DashboardConfig::new(bulbs, plugs, dimmers));

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = TcpListener::bind(addr).await?;

    eprintln!("Dashboard: http://localhost:{}/", port);
    eprintln!("Devices:");
    for device in &config.devices {
        eprintln!("  - {} ({}) @ {}", device.name, device.device_type.as_str(), device.host);
    }

    // Fetch initial device states in the background
    let config_for_fetch = config.clone();
    tokio::spawn(async move {
        eprintln!("Fetching initial device states in background...");
        for device in &config_for_fetch.devices {
            match fetch_device_state(&device.host, &device.device_type).await {
                Ok(state) => {
                    eprintln!("  - '{}': {:?}", device.name, state);
                    config_for_fetch.state_cache.lock().await.insert(device.host.clone(), state);
                },
                Err(e) => {
                    eprintln!("  - '{}': Failed to fetch state - {}", device.name, e);
                }
            }
        }
        eprintln!("Initial state fetch complete");
    });

    loop {
        let (stream, _) = listener.accept().await?;
        let io = TokioIo::new(stream);
        let config = config.clone();

        tokio::spawn(async move {
            let service = service_fn(move |req| {
                let config = config.clone();
                async move { handle_request(req, config).await }
            });

            if let Err(err) = http1::Builder::new()
                .serve_connection(io, service)
                .await
            {
                eprintln!("Server error: {}", err);
            }
        });
    }
}
