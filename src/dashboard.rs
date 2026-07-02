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

fn format_html(config: &DashboardConfig) -> String {
    let css = r#"
        body {
            font-family: system-ui, sans-serif;
            max-width: 800px;
            margin: 0 auto;
            padding: 20px;
            background: #1a1a2e;
            color: #eee;
        }
        h1 { margin-bottom: 30px; }
        .device-grid {
            display: grid;
            grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
            gap: 20px;
            margin-bottom: 30px;
        }
        .device-card {
            background: #2a2a4e;
            border-radius: 12px;
            padding: 20px;
            text-align: center;
            position: relative;
            border: 2px solid transparent;
        }
        .device-card.locked {
            border-color: #FF9800;
        }
        .device-name {
            font-size: 1.2em;
            margin-bottom: 15px;
            color: #fff;
        }
        .device-type {
            font-size: 0.8em;
            color: #888;
            margin-bottom: 10px;
        }
        .device-state {
            position: absolute;
            top: 12px;
            right: 12px;
            font-size: 0.7em;
            font-weight: 500;
            opacity: 0.8;
        }
        .device-state.on {
            color: #4CAF50;
        }
        .device-state.off {
            color: #888;
        }
        .device-state.unknown {
            color: #FFC107;
        }
        .btn-group {
            display: flex;
            gap: 10px;
            justify-content: center;
            align-items: center;
            flex-wrap: wrap;
        }
        button {
            padding: 10px 20px;
            border: none;
            border-radius: 8px;
            cursor: pointer;
            font-size: 1em;
            transition: transform 0.1s;
        }
        button:hover {
            transform: scale(1.05);
        }
        button:active {
            transform: scale(0.95);
        }
        .btn-on {
            background: #4CAF50;
            color: white;
        }
        .btn-off {
            background: #f44336;
            color: white;
        }
        .btn-lock {
            position: absolute;
            top: 8px;
            left: 60px;
            padding: 4px 8px;
            font-size: 0.7em;
            background: #555;
            color: #ccc;
            border-radius: 6px;
        }
        .btn-lock.locked {
            background: #FF9800;
            color: #fff;
        }
        .lock-badge {
            display: none;
            font-size: 0.7em;
            color: #FF9800;
            margin-bottom: 5px;
        }
        .device-card.locked .lock-badge {
            display: block;
        }
        .btn-select {
            position: absolute;
            top: 8px;
            left: 8px;
            padding: 4px 8px;
            font-size: 0.7em;
            background: #555;
            color: #ccc;
            border-radius: 6px;
        }
        .btn-select.selected {
            background: #4CAF50;
            color: #fff;
        }
        .device-card.selected {
            border-color: #4CAF50;
        }
        .device-card.locked.selected {
            border-color: #4CAF50;
            border-left-color: #FF9800;
            border-left-width: 4px;
        }
        .all-controls {
            background: #3a3a6e;
            border-radius: 12px;
            padding: 20px;
            margin-bottom: 30px;
        }
        .all-controls h2 {
            margin-top: 0;
            margin-bottom: 15px;
            text-align: center;
        }
        .controls-layout {
            display: flex;
            gap: 15px;
            align-items: center;
        }
        .vertical-buttons {
            display: flex;
            flex-direction: column;
            gap: 10px;
        }
        .slider-section {
            flex: 1;
            display: flex;
            flex-direction: column;
            gap: 10px;
        }
        .status {
            margin-top: 20px;
            padding: 10px;
            border-radius: 8px;
            display: none;
        }
        .status.success {
            background: #2e7d32;
            display: block;
        }
        .status.error {
            background: #c62828;
            display: block;
        }
        button:disabled {
            opacity: 0.6;
            cursor: not-allowed;
            transform: none !important;
        }
        button:disabled:hover {
            transform: none !important;
        }
        .spinner {
            display: inline-block;
            width: 12px;
            height: 12px;
            border: 2px solid rgba(255,255,255,.3);
            border-radius: 50%;
            border-top-color: #fff;
            animation: spin 0.8s linear infinite;
            margin-right: 5px;
            vertical-align: middle;
        }
        @keyframes spin {
            to { transform: rotate(360deg); }
        }
        .status.loading {
            background: #1565c0;
            display: block;
        }
        button .spinner {
            display: none;
        }
        button.loading .spinner {
            display: inline-block;
        }
        .brightness-controls {
            display: flex;
            align-items: center;
            gap: 10px;
            flex: 1;
        }
        .brightness-controls h3 {
            display: none;
        }
        .slider-container {
            display: flex;
            align-items: center;
            gap: 10px;
            flex: 1;
        }
        .slider-wrapper {
            display: flex;
            align-items: center;
            gap: 10px;
            flex: 1;
        }
        .brightness-slider {
            flex: 1;
            height: 8px;
            border-radius: 4px;
            background: #1a1a2e;
            outline: none;
            -webkit-appearance: none;
        }
        .brightness-slider::-webkit-slider-thumb {
            -webkit-appearance: none;
            appearance: none;
            width: 20px;
            height: 20px;
            border-radius: 50%;
            background: #4CAF50;
            cursor: pointer;
            transition: background 0.2s;
        }
        .brightness-slider::-webkit-slider-thumb:hover {
            background: #5CBF60;
        }
        .brightness-slider::-moz-range-thumb {
            width: 20px;
            height: 20px;
            border-radius: 50%;
            background: #4CAF50;
            cursor: pointer;
            border: none;
            transition: background 0.2s;
        }
        .brightness-slider::-moz-range-thumb:hover {
            background: #5CBF60;
        }
        .brightness-slider:disabled {
            opacity: 0.4;
            cursor: not-allowed;
        }
        .brightness-value {
            min-width: 45px;
            text-align: right;
            font-weight: bold;
            color: #4CAF50;
            font-size: 1.1em;
        }
        .btn-sunset-on {
            background: #FF9800;
            color: white;
        }
        .btn-sunset-off {
            background: #607D8B;
            color: white;
        }
        .preset-buttons {
            display: flex;
            gap: 8px;
            justify-content: center;
            flex-wrap: wrap;
        }
        .btn-preset {
            background: #2a4a6e;
            color: #aaccff;
            padding: 8px 16px;
            border: 1px solid #3a5a8e;
            font-size: 0.9em;
            min-width: 55px;
        }
        .btn-preset:hover {
            background: #3a5a8e;
            border-color: #4a6a9e;
        }
        .btn-preset:active {
            background: #1a3a5e;
        }
        .btn-preset:disabled {
            background: #1a2a4e;
            color: #666;
            border-color: #2a3a5e;
        }
        .color-presets {
        }
        .color-preset-buttons {
            display: flex;
            gap: 10px;
            justify-content: center;
            flex-wrap: wrap;
            padding: 4px 0;
        }
        .btn-color-preset {
            width: 36px;
            height: 36px;
            min-width: 36px;
            border-radius: 50%;
            padding: 0;
            border: 3px solid rgba(255,255,255,0.2);
            font-size: 0;
            color: transparent;
            transition: border-color 0.15s, transform 0.1s;
            box-sizing: border-box;
        }
        .btn-color-preset:hover {
            border-color: rgba(255,255,255,0.6);
        }
        .btn-color-preset .btn-text {
            display: none;
        }
        .btn-color-preset .spinner {
            width: 14px;
            height: 14px;
        }
        .btn-color-yellow {
            background: #F5C542;
        }
        .btn-color-red {
            background: #E63946;
        }
        .btn-color-white {
            background: #FFFFFF;
            border-color: #999;
        }
        .btn-color-blue {
            background: #1E88E5;
        }
        .btn-color-green {
            background: #43A047;
        }
        .btn-color-purple {
            background: #8E44AD;
        }
        .btn-color-orange {
            background: #FF6F00;
        }
        .btn-color-custom {
            width: 36px;
            height: 36px;
            min-width: 36px;
            border-radius: 50%;
            border: 3px dashed rgba(255,255,255,0.4);
            cursor: pointer;
            position: relative;
            overflow: hidden;
            display: flex;
            align-items: center;
            justify-content: center;
            background: conic-gradient(red, yellow, lime, aqua, blue, magenta, red);
            box-sizing: border-box;
            transition: border-color 0.15s, transform 0.1s;
        }
        .btn-color-custom:hover {
            border-color: rgba(255,255,255,0.8);
            transform: scale(1.05);
        }
        .btn-color-custom input[type="color"] {
            position: absolute;
            width: 100%;
            height: 100%;
            opacity: 0;
            cursor: pointer;
            border: none;
            padding: 0;
        }
        .sunset-timeline {
            display: none;
            padding: 15px 20px;
            background: linear-gradient(to bottom, #1a1a2e 0%, #2a2a4e 100%);
            border-radius: 12px;
            border: 2px solid #FF9800;
        }
        .sunset-timeline.active {
            display: block;
        }
        .timeline-header {
            display: flex;
            justify-content: space-between;
            align-items: center;
            margin-bottom: 15px;
        }
        .timeline-title {
            font-size: 0.9em;
            color: #FF9800;
            font-weight: 600;
        }
        .timeline-current {
            display: flex;
            align-items: center;
            gap: 10px;
        }
        .timeline-icon {
            font-size: 1.5em;
        }
        .timeline-stats {
            text-align: right;
        }
        .timeline-brightness {
            font-size: 1.3em;
            font-weight: bold;
            color: #FF9800;
        }
        .timeline-time {
            font-size: 0.8em;
            color: #aaa;
        }
        .timeline-graph {
            position: relative;
            height: 120px;
            background: rgba(0, 0, 0, 0.3);
            border-radius: 8px;
            overflow: hidden;
        }
        .timeline-svg {
            width: 100%;
            height: 100%;
        }
        .timeline-curve {
            fill: none;
            stroke: #FF9800;
            stroke-width: 2;
        }
        .timeline-fill {
            fill: rgba(255, 152, 0, 0.2);
        }
        .timeline-marker {
            fill: #4CAF50;
            stroke: #fff;
            stroke-width: 2;
        }
        .timeline-grid-line {
            stroke: rgba(255, 255, 255, 0.1);
            stroke-width: 1;
        }
        .timeline-label {
            fill: #888;
            font-size: 10px;
            font-family: system-ui, sans-serif;
        }
        .timeline-marker-line {
            stroke: #4CAF50;
            stroke-width: 1;
            stroke-dasharray: 4 2;
        }
        .timeline-sun-marker {
            filter: drop-shadow(0 0 2px rgba(255, 152, 0, 0.5));
        }
        .btn-edit-override {
            background: none;
            border: 2px solid #666;
            color: #888;
            padding: 4px 8px;
            font-size: 0.75em;
            border-radius: 6px;
            margin-left: 8px;
            cursor: pointer;
            transition: all 0.15s;
        }
        .btn-edit-override:hover {
            border-color: #FF9800;
            color: #FF9800;
            transform: none;
        }
        .btn-edit-override.active {
            border-color: #FF9800;
            background: #FF9800;
            color: #fff;
        }
        .timeline-graph.override-mode {
            cursor: crosshair;
        }
        .timeline-marker.override {
            fill: #FF9800;
            stroke: #fff;
            stroke-width: 2;
        }
        .timeline-marker-line.override {
            stroke: #FF9800;
        }
        .override-label {
            fill: #FF9800;
            font-size: 11px;
            font-family: system-ui, sans-serif;
            font-weight: bold;
        }
        @media (max-width: 600px) {
            .preset-buttons {
                display: none !important;
            }
        }
    "#;

    let mut device_cards = String::new();
    for device in &config.devices {
        let device_type_str = device.device_type.display_name();
        let device_type_param = device.device_type.as_str();
        device_cards.push_str(&format!(
            r#"
            <div class="device-card" data-host="{host}" data-device-type="{dtype}">
                <button class="btn-select" onclick="toggleSelect('{host}')" data-select-btn>Select</button>
                <button class="btn-lock" onclick="toggleLock('{host}')" data-lock-btn>Lock</button>
                <div class="lock-badge" data-lock-badge>Locked</div>
                <div class="device-type">{display}</div>
                <div class="device-name">{name}</div>
                <div class="device-state unknown" data-state-display>Loading...</div>
                <div class="btn-group">
                    <button class="btn-on" onclick="control(this, '{host}', '{dtype}', 'on')">
                        <span class="spinner"></span>
                        <span class="btn-text">On</span>
                    </button>
                    <button class="btn-off" onclick="control(this, '{host}', '{dtype}', 'off')">
                        <span class="spinner"></span>
                        <span class="btn-text">Off</span>
                    </button>
                </div>
            </div>
            "#,
            host = device.host,
            dtype = device_type_param,
            display = device_type_str,
            name = device.name,
        ));
    }

    format!(
        r#"<!DOCTYPE html>
<html>
<head>
    <title>Kasa Dashboard</title>
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <style>{}</style>
</head>
<body>
    <div class="all-controls">
        <div class="controls-layout">
            <div class="vertical-buttons">
                <button class="btn-on" onclick="controlAll('on')">
                    <span class="spinner"></span>
                    <span class="btn-text">All On</span>
                </button>
                <button class="btn-off" onclick="controlAll('off')">
                    <span class="spinner"></span>
                    <span class="btn-text">All Off</span>
                </button>
                <button id="sunsetOnBtn" class="btn-sunset-on" onclick="toggleSunset(true)" style="display: none;">
                    <span class="spinner"></span>
                    <span class="btn-text">Sunset On</span>
                </button>
                <button id="sunsetOffBtn" class="btn-sunset-off" onclick="toggleSunset(false)" style="display: none;">
                    <span class="spinner"></span>
                    <span class="btn-text">Sunset Off</span>
                </button>
            </div>
            <div class="slider-section">
                <div class="brightness-controls" id="manualBrightnessControls">
                    <h3>Brightness</h3>
                    <div class="slider-container">
                        <div class="slider-wrapper">
                            <input
                                type="range"
                                id="brightnessSlider"
                                class="brightness-slider"
                                min="1"
                                max="100"
                                value="50"
                                oninput="updateBrightnessDisplay(this.value)"
                                onchange="setBrightnessAll(this.value)"
                            >
                            <span id="brightnessValue" class="brightness-value">50%</span>
                        </div>
                    </div>
                </div>
                <div class="sunset-timeline" id="sunsetTimeline">
                    <div class="timeline-header">
                        <div class="timeline-title">🌅 SUNSET MODE ACTIVE<button class="btn-edit-override" id="overrideBtn" onclick="toggleOverrideMode()" title="Manual override">✏️</button></div>
                        <div class="timeline-current">
                            <div class="timeline-stats">
                                <div class="timeline-brightness" id="timelineBrightness">---%</div>
                                <div class="timeline-time" id="timelineTime">--:--</div>
                            </div>
                        </div>
                    </div>
                    <div class="timeline-graph">
                        <svg class="timeline-svg" id="timelineSvg" viewBox="0 0 800 120" preserveAspectRatio="none">
                            <!-- Grid lines -->
                            <line class="timeline-grid-line" x1="0" y1="30" x2="800" y2="30"/>
                            <line class="timeline-grid-line" x1="0" y1="60" x2="800" y2="60"/>
                            <line class="timeline-grid-line" x1="0" y1="90" x2="800" y2="90"/>
                            <!-- Time labels -->
                            <text class="timeline-label" x="5" y="115">00:00</text>
                            <text class="timeline-label" x="200" y="115">06:00</text>
                            <text class="timeline-label" x="400" y="115">12:00</text>
                            <text class="timeline-label" x="600" y="115">18:00</text>
                            <text class="timeline-label" x="795" y="115" text-anchor="end">24:00</text>
                            <!-- Brightness curve will be added by JavaScript -->
                        </svg>
                    </div>
                </div>
                <div class="preset-buttons">
                    <button class="btn-preset" onclick="setBrightnessPreset(1)">
                        <span class="spinner"></span>
                        <span class="btn-text">1%</span>
                    </button>
                    <button class="btn-preset" onclick="setBrightnessPreset(25)">
                        <span class="spinner"></span>
                        <span class="btn-text">25%</span>
                    </button>
                    <button class="btn-preset" onclick="setBrightnessPreset(50)">
                        <span class="spinner"></span>
                        <span class="btn-text">50%</span>
                    </button>
                    <button class="btn-preset" onclick="setBrightnessPreset(75)">
                        <span class="spinner"></span>
                        <span class="btn-text">75%</span>
                    </button>
                    <button class="btn-preset" onclick="setBrightnessPreset(100)">
                        <span class="spinner"></span>
                        <span class="btn-text">100%</span>
                    </button>
                </div>
                <div class="color-presets">
                    <div class="color-preset-buttons">
                        <button class="btn-color-preset btn-color-yellow" title="Yellow" onclick="setColorPreset(0, 348, 60, 50)">
                            <span class="spinner"></span>
                            <span class="btn-text">Yellow</span>
                        </button>
                        <button class="btn-color-preset btn-color-red" title="Red" onclick="setColorPreset(0, 354, 96, 52)">
                            <span class="spinner"></span>
                            <span class="btn-text">Red</span>
                        </button>
                        <button class="btn-color-preset btn-color-white" title="White" onclick="setColorPreset(0, 0, 0, 100)">
                            <span class="spinner"></span>
                            <span class="btn-text">White</span>
                        </button>
                        <button class="btn-color-preset btn-color-blue" title="Blue" onclick="setColorPreset(0, 240, 100, 50)">
                            <span class="spinner"></span>
                            <span class="btn-text">Blue</span>
                        </button>
                        <button class="btn-color-preset btn-color-green" title="Green" onclick="setColorPreset(0, 120, 100, 50)">
                            <span class="spinner"></span>
                            <span class="btn-text">Green</span>
                        </button>
                        <button class="btn-color-preset btn-color-purple" title="Purple" onclick="setColorPreset(0, 270, 100, 50)">
                            <span class="spinner"></span>
                            <span class="btn-text">Purple</span>
                        </button>
                        <button class="btn-color-preset btn-color-orange" title="Orange" onclick="setColorPreset(0, 30, 100, 50)">
                            <span class="spinner"></span>
                            <span class="btn-text">Orange</span>
                        </button>
                        <label class="btn-color-custom" title="Custom color">
                            <input type="color" id="customColorPicker" oninput="debouncedApplyCustomColor(this.value)">
                        </label>
                    </div>
                </div>
            </div>
        </div>
    </div>

    <div class="device-grid">
        {}
    </div>

    <div id="status" class="status"></div>

    <script>
        let lockedHosts = new Set();
        let selectedHosts = new Set();
        let timelineUpdateInterval = null;
        let sunsetEnabled = false;
        let overrideMode = false;
        let overrideValue = null;
        let isDragging = false;
        let lastTimelineData = null;
        let overrideDebounceTimer = null;

        function updateDeviceState(host, state) {{
            const deviceCard = document.querySelector(`[data-host="${{host}}"]`);
            if (!deviceCard) return;

            const stateDisplay = deviceCard.querySelector('[data-state-display]');
            if (!stateDisplay) return;

            if (state.Plug !== undefined) {{
                const isOn = state.Plug.is_on;
                stateDisplay.textContent = isOn ? 'On' : 'Off';
                stateDisplay.className = `device-state ${{isOn ? 'on' : 'off'}}`;
            }} else if (state.Bulb !== undefined) {{
                const isOn = state.Bulb.is_on;
                const brightness = state.Bulb.brightness;
                stateDisplay.textContent = `${{isOn ? 'On' : 'Off'}} · ${{brightness}}%`;
                stateDisplay.className = `device-state ${{isOn ? 'on' : 'off'}}`;
            }} else if (state.Dimmer !== undefined) {{
                const isOn = state.Dimmer.is_on;
                const brightness = state.Dimmer.brightness;
                stateDisplay.textContent = `${{isOn ? 'On' : 'Off'}} · ${{brightness}}%`;
                stateDisplay.className = `device-state ${{isOn ? 'on' : 'off'}}`;
            }}
        }}

        function updateLockDisplay() {{
            document.querySelectorAll('.device-card').forEach(card => {{
                const host = card.dataset.host;
                const lockBtn = card.querySelector('[data-lock-btn]');
                if (lockedHosts.has(host)) {{
                    card.classList.add('locked');
                    if (lockBtn) lockBtn.classList.add('locked');
                }} else {{
                    card.classList.remove('locked');
                    if (lockBtn) lockBtn.classList.remove('locked');
                }}
            }});
        }}

        function updateSelectDisplay() {{
            document.querySelectorAll('.device-card').forEach(card => {{
                const host = card.dataset.host;
                const selectBtn = card.querySelector('[data-select-btn]');
                if (selectedHosts.has(host)) {{
                    card.classList.add('selected');
                    if (selectBtn) selectBtn.classList.add('selected');
                }} else {{
                    card.classList.remove('selected');
                    if (selectBtn) selectBtn.classList.remove('selected');
                }}
            }});
        }}

        async function fetchLockStatus() {{
            try {{
                const resp = await fetch('/get-locks');
                if (resp.ok) {{
                    const hosts = await resp.json();
                    lockedHosts = new Set(hosts);
                    updateLockDisplay();
                }}
            }} catch (e) {{
                console.error('Error fetching lock status:', e);
            }}
        }}

        async function fetchSelectStatus() {{
            try {{
                const resp = await fetch('/get-selections');
                if (resp.ok) {{
                    const hosts = await resp.json();
                    selectedHosts = new Set(hosts);
                    updateSelectDisplay();
                    // Update sunset display in case we need to show/hide timeline
                    updateSunsetDisplay(sunsetEnabled);
                }}
            }} catch (e) {{
                console.error('Error fetching selection status:', e);
            }}
        }}

        async function toggleLock(host) {{
            try {{
                const resp = await fetch('/toggle-lock', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/x-www-form-urlencoded' }},
                    body: `host=${{encodeURIComponent(host)}}`
                }});
                if (resp.ok) {{
                    const data = await resp.json();
                    if (data.locked) {{
                        lockedHosts.add(host);
                    }} else {{
                        lockedHosts.delete(host);
                    }}
                    updateLockDisplay();
                }}
            }} catch (e) {{
                console.error('Error toggling lock:', e);
            }}
        }}

        async function toggleSelect(host) {{
            try {{
                const resp = await fetch('/toggle-select', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/x-www-form-urlencoded' }},
                    body: `host=${{encodeURIComponent(host)}}`
                }});
                if (resp.ok) {{
                    const data = await resp.json();
                    if (data.selected) {{
                        selectedHosts.add(host);
                    }} else {{
                        selectedHosts.delete(host);
                    }}
                    updateSelectDisplay();
                    // Refresh sunset display to show/hide timeline based on selection
                    updateSunsetDisplay(sunsetEnabled);
                }}
            }} catch (e) {{
                console.error('Error toggling selection:', e);
            }}
        }}

        async function fetchStates() {{
            try {{
                const resp = await fetch('/get-states');
                if (resp.ok) {{
                    const states = await resp.json();
                    for (const [host, state] of Object.entries(states)) {{
                        updateDeviceState(host, state);
                    }}
                }} else {{
                    console.error('Failed to fetch device states:', resp.statusText);
                }}
            }} catch (e) {{
                console.error('Error fetching device states:', e);
            }}
        }}

        // Fetch states, sunset status, lock status, and selection status on page load
        window.addEventListener('DOMContentLoaded', () => {{
            fetchStates();
            fetchSunsetStatus();
            fetchLockStatus();
            fetchSelectStatus();
        }});

        async function control(buttonEl, host, deviceType, action) {{
            const statusEl = document.getElementById('status');
            const deviceCard = buttonEl.closest('.device-card');
            const deviceButtons = deviceCard.querySelectorAll('button:not([data-lock-btn])');

            // Disable only this device's buttons and show loading state
            deviceButtons.forEach(btn => {{
                btn.disabled = true;
                btn.classList.add('loading');
            }});

            // Show loading in status area
            statusEl.textContent = `Sending ${{action}} command...`;
            statusEl.className = 'status loading';

            try {{
                const resp = await fetch('/control', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/x-www-form-urlencoded' }},
                    body: `host=${{encodeURIComponent(host)}}&device_type=${{deviceType}}&action=${{action}}`
                }});

                if (resp.ok) {{
                    statusEl.textContent = `${{action.toUpperCase()}} sent successfully`;
                    statusEl.className = 'status success';

                    // Update local state display
                    const isOn = action === 'on';
                    const stateDisplay = deviceCard.querySelector('[data-state-display]');
                    if (stateDisplay) {{
                        if (deviceType === 'plug') {{
                            stateDisplay.textContent = isOn ? 'On' : 'Off';
                            stateDisplay.className = `device-state ${{isOn ? 'on' : 'off'}}`;
                        }} else {{
                            // For bulbs and dimmers, preserve brightness in display
                            const currentText = stateDisplay.textContent;
                            const brightnessMatch = currentText.match(/(\d+)%/);
                            const brightness = brightnessMatch ? brightnessMatch[1] : '0';
                            stateDisplay.textContent = `${{isOn ? 'On' : 'Off'}} · ${{brightness}}%`;
                            stateDisplay.className = `device-state ${{isOn ? 'on' : 'off'}}`;
                        }}
                    }}
                }} else {{
                    statusEl.textContent = `Error: ${{resp.statusText}}`;
                    statusEl.className = 'status error';
                }}
            }} catch (e) {{
                statusEl.textContent = `Error: ${{e.message}}`;
                statusEl.className = 'status error';
            }} finally {{
                // Re-enable this device's buttons and hide spinners
                deviceButtons.forEach(btn => {{
                    btn.disabled = false;
                    btn.classList.remove('loading');
                }});
            }}

            setTimeout(() => {{ statusEl.style.display = 'none'; }}, 2000);
        }}

        async function controlAll(action) {{
            const statusEl = document.getElementById('status');
            const allButtons = document.querySelectorAll('button');
            const slider = document.getElementById('brightnessSlider');

            // Disable all buttons and slider, show loading state
            allButtons.forEach(btn => {{
                btn.disabled = true;
                btn.classList.add('loading');
            }});
            if (slider) slider.disabled = true;

            // Show loading in status area
            statusEl.textContent = `Sending ${{action}} to all devices...`;
            statusEl.className = 'status loading';

            try {{
                const resp = await fetch('/control-all', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/x-www-form-urlencoded' }},
                    body: `action=${{action}}`
                }});

                if (resp.ok) {{
                    statusEl.textContent = `All devices ${{action.toUpperCase()}} sent successfully`;
                    statusEl.className = 'status success';

                    // Update device state displays (all if none selected, otherwise only selected)
                    const isOn = action === 'on';
                    const allSelected = selectedHosts.size === 0;
                    document.querySelectorAll('.device-card').forEach(card => {{
                        const host = card.dataset.host;
                        if (!allSelected && !selectedHosts.has(host)) return;
                        const stateDisplay = card.querySelector('[data-state-display]');
                        if (stateDisplay) {{
                            const currentText = stateDisplay.textContent;
                            const brightnessMatch = currentText.match(/(\d+)%/);
                            if (brightnessMatch) {{
                                const brightness = brightnessMatch[1];
                                stateDisplay.textContent = `${{isOn ? 'On' : 'Off'}} · ${{brightness}}%`;
                            }} else {{
                                stateDisplay.textContent = isOn ? 'On' : 'Off';
                            }}
                            stateDisplay.className = `device-state ${{isOn ? 'on' : 'off'}}`;
                        }}
                    }});
                }} else {{
                    statusEl.textContent = `Error: ${{resp.statusText}}`;
                    statusEl.className = 'status error';
                }}
            }} catch (e) {{
                statusEl.textContent = `Error: ${{e.message}}`;
                statusEl.className = 'status error';
            }} finally {{
                // Re-enable all buttons and slider, hide spinners
                allButtons.forEach(btn => {{
                    btn.disabled = false;
                    btn.classList.remove('loading');
                }});
                if (slider) slider.disabled = false;
            }}

            setTimeout(() => {{ statusEl.style.display = 'none'; }}, 2000);
        }}

        function updateBrightnessDisplay(value) {{
            document.getElementById('brightnessValue').textContent = value + '%';
        }}

        async function setBrightnessAll(brightness) {{
            const statusEl = document.getElementById('status');
            const slider = document.getElementById('brightnessSlider');
            const allControlButtons = document.querySelectorAll('.all-controls button');

            // Disable all controls in the All Devices section
            allControlButtons.forEach(btn => {{
                btn.disabled = true;
                btn.classList.add('loading');
            }});
            slider.disabled = true;

            // Show loading status
            statusEl.textContent = `Setting brightness to ${{brightness}}% for all bulbs/dimmers...`;
            statusEl.className = 'status loading';

            try {{
                const resp = await fetch('/set-brightness-all', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/x-www-form-urlencoded' }},
                    body: `brightness=${{encodeURIComponent(brightness)}}`
                }});

                if (resp.ok) {{
                    statusEl.textContent = `Brightness set to ${{brightness}}%`;
                    statusEl.className = 'status success';

                    // Update brightness in bulb/dimmer state displays (all if none selected, otherwise only selected)
                    const allSelected = selectedHosts.size === 0;
                    document.querySelectorAll('.device-card').forEach(card => {{
                        const host = card.dataset.host;
                        if (!allSelected && !selectedHosts.has(host)) return;
                        const dtype = card.dataset.deviceType;
                        if (dtype === 'plug') return;
                        const stateDisplay = card.querySelector('[data-state-display]');
                        if (stateDisplay) {{
                            const currentText = stateDisplay.textContent;
                            const isOn = currentText.toLowerCase().startsWith('on');
                            stateDisplay.textContent = `${{isOn ? 'On' : 'Off'}} · ${{brightness}}%`;
                        }}
                    }});
                }} else {{
                    const errorText = await resp.text();
                    statusEl.textContent = `Error: ${{errorText}}`;
                    statusEl.className = 'status error';
                }}
            }} catch (e) {{
                statusEl.textContent = `Error: ${{e.message}}`;
                statusEl.className = 'status error';
            }} finally {{
                // Re-enable all controls
                allControlButtons.forEach(btn => {{
                    btn.disabled = false;
                    btn.classList.remove('loading');
                }});
                slider.disabled = false;
            }}

            setTimeout(() => {{ statusEl.style.display = 'none'; }}, 2000);
        }}

        function setBrightnessPreset(value) {{
            // Update slider position
            const slider = document.getElementById('brightnessSlider');
            slider.value = value;
            updateBrightnessDisplay(value);

            // Trigger brightness change
            setBrightnessAll(value);
        }}

        async function setColorPreset(colorTemp, hue, saturation, brightness) {{
            const statusEl = document.getElementById('status');
            const allControlButtons = document.querySelectorAll('.all-controls button');
            const slider = document.getElementById('brightnessSlider');

            // Disable all controls in the All Devices section
            allControlButtons.forEach(btn => {{
                btn.disabled = true;
                btn.classList.add('loading');
            }});
            slider.disabled = true;

            // Show loading status
            statusEl.textContent = `Setting color preset for all bulbs...`;
            statusEl.className = 'status loading';

            try {{
                const resp = await fetch('/set-color-all', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/x-www-form-urlencoded' }},
                    body: `color_temp=${{encodeURIComponent(colorTemp)}}&hue=${{encodeURIComponent(hue)}}&saturation=${{encodeURIComponent(saturation)}}&brightness=${{encodeURIComponent(brightness)}}`
                }});

                if (resp.ok) {{
                    statusEl.textContent = `Color preset applied to all bulbs`;
                    statusEl.className = 'status success';

                    // Update slider and brightness display
                    slider.value = brightness;
                    updateBrightnessDisplay(brightness);

                    // Update brightness in bulb state displays (all if none selected, otherwise only selected bulbs)
                    const allSelected = selectedHosts.size === 0;
                    document.querySelectorAll('.device-card').forEach(card => {{
                        const host = card.dataset.host;
                        if (!allSelected && !selectedHosts.has(host)) return;
                        const dtype = card.dataset.deviceType;
                        if (dtype !== 'bulb') return;
                        const stateDisplay = card.querySelector('[data-state-display]');
                        if (stateDisplay) {{
                            const currentText = stateDisplay.textContent;
                            if (currentText.includes('·')) {{
                                const isOn = currentText.toLowerCase().startsWith('on');
                                stateDisplay.textContent = `${{isOn ? 'On' : 'Off'}} · ${{brightness}}%`;
                            }}
                        }}
                    }});
                }} else {{
                    const errorText = await resp.text();
                    statusEl.textContent = `Error: ${{errorText}}`;
                    statusEl.className = 'status error';
                }}
            }} catch (e) {{
                statusEl.textContent = `Error: ${{e.message}}`;
                statusEl.className = 'status error';
            }} finally {{
                // Re-enable all controls
                allControlButtons.forEach(btn => {{
                    btn.disabled = false;
                    btn.classList.remove('loading');
                }});
                slider.disabled = false;
            }}

            setTimeout(() => {{ statusEl.style.display = 'none'; }}, 2000);
        }}

        function hexToHsl(hex) {{
            let r = parseInt(hex.slice(1, 3), 16) / 255;
            let g = parseInt(hex.slice(3, 5), 16) / 255;
            let b = parseInt(hex.slice(5, 7), 16) / 255;
            const max = Math.max(r, g, b), min = Math.min(r, g, b);
            let h, s, l = (max + min) / 2;
            if (max === min) {{
                h = s = 0;
            }} else {{
                const d = max - min;
                s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
                switch (max) {{
                    case r: h = ((g - b) / d + (g < b ? 6 : 0)) / 6; break;
                    case g: h = ((b - r) / d + 2) / 6; break;
                    case b: h = ((r - g) / d + 4) / 6; break;
                }}
            }}
            return {{
                h: Math.round(h * 360),
                s: Math.round(s * 100),
                l: Math.round(l * 100)
            }};
        }}

        const COLOR_NAMES = [
            [0,   100, 50,  'Red'],
            [15,  100, 50,  'Vermilion'],
            [30,  100, 50,  'Orange'],
            [45,  100, 50,  'Amber'],
            [60,  100, 50,  'Yellow'],
            [75,  80,  50,  'Lime'],
            [120, 100, 35,  'Green'],
            [150, 100, 40,  'Emerald'],
            [170, 100, 40,  'Teal'],
            [180, 100, 40,  'Cyan'],
            [200, 100, 45,  'Sky Blue'],
            [220, 100, 50,  'Blue'],
            [240, 100, 50,  'Indigo'],
            [270, 100, 50,  'Purple'],
            [290, 100, 50,  'Violet'],
            [310, 100, 50,  'Magenta'],
            [330, 100, 50,  'Pink'],
            [345, 100, 50,  'Rose'],
        ];

        function colorName(h, s, l) {{
            if (l <= 10) return 'Black';
            if (l >= 95) return 'White';
            if (s <= 10) {{
                if (l < 30) return 'Dark Gray';
                if (l < 60) return 'Gray';
                return 'Light Gray';
            }}
            if (s <= 25) {{
                if (l < 40) return 'Dark Gray';
                if (l < 70) return 'Silver';
                return 'Off-White';
            }}
            // Find nearest named hue
            let bestName = COLOR_NAMES[0][3];
            let bestDist = 999;
            for (const [ch, cs, cl, name] of COLOR_NAMES) {{
                // Hue wraps around 360
                let dh = Math.abs(h - ch);
                if (dh > 180) dh = 360 - dh;
                const dist = dh;
                if (dist < bestDist) {{
                    bestDist = dist;
                    bestName = name;
                }}
            }}
            if (l < 25) return 'Dark ' + bestName;
            if (l > 75) return 'Light ' + bestName;
            return bestName;
        }}

        let customColorTimer = null;
        function debouncedApplyCustomColor(hex) {{
            const label = document.querySelector('.btn-color-custom');
            label.style.background = hex;
            const hsl = hexToHsl(hex);
            label.title = colorName(hsl.h, hsl.s, hsl.l);
            if (customColorTimer) clearTimeout(customColorTimer);
            customColorTimer = setTimeout(() => applyCustomColor(hex), 300);
        }}

        function applyCustomColor(hex) {{
            const hsl = hexToHsl(hex);
            const label = document.querySelector('.btn-color-custom');
            label.style.background = hex;
            setColorPreset(0, hsl.h, hsl.s, hsl.l);
        }}

        function toggleOverrideMode() {{
            overrideMode = !overrideMode;
            const btn = document.getElementById('overrideBtn');
            const graph = document.querySelector('.timeline-graph');

            if (overrideMode) {{
                btn.classList.add('active');
                graph.classList.add('override-mode');
                setupTimelineDrag();
            }} else {{
                btn.classList.remove('active');
                graph.classList.remove('override-mode');
                teardownTimelineDrag();
                // Clear override on backend
                fetch('/sunset-override', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/x-www-form-urlencoded' }},
                    body: 'clear=true'
                }});
                overrideValue = null;
                // Redraw timeline without override marker
                if (lastTimelineData) drawTimeline(lastTimelineData);
            }}
        }}

        function getTimelineXFromEvent(e, svg) {{
            const rect = svg.getBoundingClientRect();
            const clientX = e.touches ? e.touches[0].clientX : e.clientX;
            const relX = (clientX - rect.left) / rect.width;
            return Math.max(0, Math.min(1, relX));
        }}

        function interpolateBrightness(fraction) {{
            if (!lastTimelineData || !lastTimelineData.brightness_curve) return 50;
            const curve = lastTimelineData.brightness_curve;
            const hour = fraction * 24;
            // Find surrounding points
            for (let i = 0; i < curve.length - 1; i++) {{
                const [h0, b0] = curve[i];
                const [h1, b1] = curve[i + 1];
                if (hour >= h0 && hour <= h1) {{
                    const t = (hour - h0) / (h1 - h0);
                    return Math.round(b0 + t * (b1 - b0));
                }}
            }}
            return curve[curve.length - 1][1];
        }}

        function handleTimelineDrag(e) {{
            if (!overrideMode) return;
            e.preventDefault();
            const svg = document.getElementById('timelineSvg');
            const fraction = getTimelineXFromEvent(e, svg);
            const brightness = interpolateBrightness(fraction);
            overrideValue = brightness;
            // Update display immediately
            document.getElementById('timelineBrightness').textContent = brightness + '%';
            // Redraw with override marker
            if (lastTimelineData) drawTimeline(lastTimelineData);
            // Debounce the API call
            if (overrideDebounceTimer) clearTimeout(overrideDebounceTimer);
            overrideDebounceTimer = setTimeout(() => {{
                fetch('/sunset-override', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/x-www-form-urlencoded' }},
                    body: `brightness=${{brightness}}`
                }});
            }}, 200);
        }}

        function onDragStart(e) {{
            if (!overrideMode) return;
            isDragging = true;
            handleTimelineDrag(e);
        }}

        function onDragMove(e) {{
            if (!isDragging) return;
            handleTimelineDrag(e);
        }}

        function onDragEnd(e) {{
            isDragging = false;
        }}

        function setupTimelineDrag() {{
            const graph = document.querySelector('.timeline-graph');
            graph.addEventListener('mousedown', onDragStart);
            graph.addEventListener('touchstart', onDragStart, {{ passive: false }});
            window.addEventListener('mousemove', onDragMove);
            window.addEventListener('touchmove', onDragMove, {{ passive: false }});
            window.addEventListener('mouseup', onDragEnd);
            window.addEventListener('touchend', onDragEnd);
        }}

        function teardownTimelineDrag() {{
            const graph = document.querySelector('.timeline-graph');
            graph.removeEventListener('mousedown', onDragStart);
            graph.removeEventListener('touchstart', onDragStart);
            window.removeEventListener('mousemove', onDragMove);
            window.removeEventListener('touchmove', onDragMove);
            window.removeEventListener('mouseup', onDragEnd);
            window.removeEventListener('touchend', onDragEnd);
            isDragging = false;
        }}

        async function fetchSunsetStatus() {{
            try {{
                const resp = await fetch('/sunset-status');
                if (resp.ok) {{
                    const data = await resp.json();
                    sunsetEnabled = data.enabled;
                    if (data.override !== undefined && data.override !== null) {{
                        overrideValue = data.override;
                        overrideMode = true;
                        const btn = document.getElementById('overrideBtn');
                        const graph = document.querySelector('.timeline-graph');
                        if (btn) btn.classList.add('active');
                        if (graph) graph.classList.add('override-mode');
                        setupTimelineDrag();
                    }}
                    updateSunsetDisplay(data.enabled);
                }} else {{
                    console.error('Failed to fetch sunset status:', resp.statusText);
                }}
            }} catch (e) {{
                console.error('Error fetching sunset status:', e);
            }}
        }}

        function updateSunsetDisplay(enabled) {{
            sunsetEnabled = enabled;
            const sunsetOnBtn = document.getElementById('sunsetOnBtn');
            const sunsetOffBtn = document.getElementById('sunsetOffBtn');
            const manualControls = document.getElementById('manualBrightnessControls');
            const presetButtons = document.querySelector('.preset-buttons');
            const colorPresets = document.querySelector('.color-presets');
            const timeline = document.getElementById('sunsetTimeline');

            // Check if any devices are selected
            const hasSelection = selectedHosts.size > 0;

            if (enabled && !hasSelection) {{
                // Sunset mode ON, no devices selected -> show timeline
                sunsetOnBtn.style.display = 'none';
                sunsetOffBtn.style.display = 'block';
                manualControls.style.display = 'none';
                presetButtons.style.display = 'none';
                colorPresets.style.display = 'none';
                timeline.classList.add('active');
                fetchAndDrawTimeline();

                // Update timeline every minute
                if (timelineUpdateInterval) {{
                    clearInterval(timelineUpdateInterval);
                }}
                timelineUpdateInterval = setInterval(fetchAndDrawTimeline, 60000);
            }} else {{
                // Either sunset OFF, or sunset ON with selections -> show manual controls
                if (enabled) {{
                    sunsetOnBtn.style.display = 'none';
                    sunsetOffBtn.style.display = 'block';
                }} else {{
                    sunsetOnBtn.style.display = 'block';
                    sunsetOffBtn.style.display = 'none';
                }}
                manualControls.style.display = 'flex';
                presetButtons.style.display = 'flex';
                colorPresets.style.display = 'block';
                timeline.classList.remove('active');

                // Stop timeline updates
                if (timelineUpdateInterval) {{
                    clearInterval(timelineUpdateInterval);
                    timelineUpdateInterval = null;
                }}
            }}
        }}

        async function fetchAndDrawTimeline() {{
            try {{
                const resp = await fetch('/sunset-timeline');
                if (resp.ok) {{
                    const data = await resp.json();
                    drawTimeline(data);
                }} else {{
                    console.error('Failed to fetch timeline:', resp.statusText);
                }}
            }} catch (e) {{
                console.error('Error fetching timeline:', e);
            }}
        }}

        function drawTimeline(data) {{
            lastTimelineData = data;
            const svg = document.getElementById('timelineSvg');
            const width = 800;
            const height = 120;
            const padding = {{ top: 10, bottom: 20, left: 0, right: 0 }};
            const graphHeight = height - padding.top - padding.bottom;

            // Update current stats (show override value if active)
            if (overrideMode && overrideValue !== null) {{
                document.getElementById('timelineBrightness').textContent = overrideValue + '%';
            }} else {{
                document.getElementById('timelineBrightness').textContent = data.current_brightness + '%';
            }}
            const timeStr = String(data.current_hour).padStart(2, '0') + ':' + String(data.current_minute).padStart(2, '0');
            document.getElementById('timelineTime').textContent = timeStr;

            // Clear existing dynamic elements
            svg.querySelectorAll('.timeline-curve, .timeline-fill, .timeline-marker, .timeline-marker-line, .timeline-sun-marker, .override-label').forEach(el => el.remove());

            // Generate path for brightness curve
            let pathData = '';
            let fillPathData = '';

            data.brightness_curve.forEach((point, index) => {{
                const [hour, brightness] = point;
                const x = (hour / 24) * width;
                const y = padding.top + graphHeight - (brightness / 100) * graphHeight;

                if (index === 0) {{
                    pathData = `M ${{x}} ${{y}}`;
                    fillPathData = `M ${{x}} ${{height - padding.bottom}}`;
                }} else {{
                    pathData += ` L ${{x}} ${{y}}`;
                }}
                fillPathData += ` L ${{x}} ${{y}}`;
            }});

            // Close the fill path
            fillPathData += ` L ${{width}} ${{height - padding.bottom}} Z`;

            // Create fill area
            const fill = document.createElementNS('http://www.w3.org/2000/svg', 'path');
            fill.setAttribute('class', 'timeline-fill');
            fill.setAttribute('d', fillPathData);
            svg.appendChild(fill);

            // Create curve line
            const curve = document.createElementNS('http://www.w3.org/2000/svg', 'path');
            curve.setAttribute('class', 'timeline-curve');
            curve.setAttribute('d', pathData);
            svg.appendChild(curve);

            // Add sunrise marker
            const sunriseX = ((data.sunrise_hour + data.sunrise_minute / 60) / 24) * width;
            const sunriseMarker = document.createElementNS('http://www.w3.org/2000/svg', 'text');
            sunriseMarker.setAttribute('class', 'timeline-sun-marker');
            sunriseMarker.setAttribute('x', sunriseX);
            sunriseMarker.setAttribute('y', '15');
            sunriseMarker.setAttribute('text-anchor', 'middle');
            sunriseMarker.setAttribute('font-size', '12');
            sunriseMarker.setAttribute('fill', '#FFA726');
            sunriseMarker.textContent = '☀️';
            svg.appendChild(sunriseMarker);

            // Add sunset marker
            const sunsetX = ((data.sunset_hour + data.sunset_minute / 60) / 24) * width;
            const sunsetMarker = document.createElementNS('http://www.w3.org/2000/svg', 'text');
            sunsetMarker.setAttribute('class', 'timeline-sun-marker');
            sunsetMarker.setAttribute('x', sunsetX);
            sunsetMarker.setAttribute('y', '15');
            sunsetMarker.setAttribute('text-anchor', 'middle');
            sunsetMarker.setAttribute('font-size', '12');
            sunsetMarker.setAttribute('fill', '#FF6F00');
            sunsetMarker.textContent = '🌙';
            svg.appendChild(sunsetMarker);

            // Add current time marker
            const currentX = ((data.current_hour + data.current_minute / 60) / 24) * width;
            const currentY = padding.top + graphHeight - (data.current_brightness / 100) * graphHeight;

            // Marker line
            const markerLine = document.createElementNS('http://www.w3.org/2000/svg', 'line');
            markerLine.setAttribute('class', 'timeline-marker-line');
            markerLine.setAttribute('x1', currentX);
            markerLine.setAttribute('y1', padding.top);
            markerLine.setAttribute('x2', currentX);
            markerLine.setAttribute('y2', height - padding.bottom);
            svg.appendChild(markerLine);

            // Marker circle
            const marker = document.createElementNS('http://www.w3.org/2000/svg', 'circle');
            marker.setAttribute('class', 'timeline-marker' + (overrideMode && overrideValue !== null ? ' override' : ''));
            marker.setAttribute('cx', currentX);
            marker.setAttribute('cy', currentY);
            marker.setAttribute('r', '5');
            svg.appendChild(marker);

            // Draw override marker if active
            if (overrideMode && overrideValue !== null) {{
                const overrideY = padding.top + graphHeight - (overrideValue / 100) * graphHeight;

                // Horizontal dashed line at override brightness
                const overrideLine = document.createElementNS('http://www.w3.org/2000/svg', 'line');
                overrideLine.setAttribute('class', 'timeline-marker-line override');
                overrideLine.setAttribute('x1', 0);
                overrideLine.setAttribute('y1', overrideY);
                overrideLine.setAttribute('x2', width);
                overrideLine.setAttribute('y2', overrideY);
                overrideLine.setAttribute('stroke-dasharray', '6 3');
                svg.appendChild(overrideLine);

                // Override label
                const label = document.createElementNS('http://www.w3.org/2000/svg', 'text');
                label.setAttribute('class', 'override-label');
                label.setAttribute('x', width - 5);
                label.setAttribute('y', overrideY - 4);
                label.setAttribute('text-anchor', 'end');
                label.textContent = overrideValue + '%';
                svg.appendChild(label);
            }}
        }}

        async function toggleSunset(enable) {{
            const statusEl = document.getElementById('status');
            const sunsetOnBtn = document.getElementById('sunsetOnBtn');
            const sunsetOffBtn = document.getElementById('sunsetOffBtn');
            const activeBtn = enable ? sunsetOnBtn : sunsetOffBtn;

            // Disable sunset button and show loading
            activeBtn.disabled = true;
            activeBtn.classList.add('loading');

            // Show loading in status area
            statusEl.textContent = `Turning Sunset ${{enable ? 'ON' : 'OFF'}}...`;
            statusEl.className = 'status loading';

            try {{
                const resp = await fetch('/sunset-toggle', {{
                    method: 'POST',
                    headers: {{ 'Content-Type': 'application/x-www-form-urlencoded' }},
                    body: `enable=${{enable}}`
                }});

                if (resp.ok) {{
                    statusEl.textContent = `Sunset turned ${{enable ? 'ON' : 'OFF'}}`;
                    statusEl.className = 'status success';
                    updateSunsetDisplay(enable);
                }} else {{
                    statusEl.textContent = `Error: ${{resp.statusText}}`;
                    statusEl.className = 'status error';
                }}
            }} catch (e) {{
                statusEl.textContent = `Error: ${{e.message}}`;
                statusEl.className = 'status error';
            }} finally {{
                // Re-enable sunset buttons
                activeBtn.disabled = false;
                activeBtn.classList.remove('loading');
            }}

            setTimeout(() => {{ statusEl.style.display = 'none'; }}, 2000);
        }}
    </script>
</body>
</html>"#,
        css, device_cards
    )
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

fn parse_form_data(body: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for pair in body.split('&') {
        if let Some((key, value)) = pair.split_once('=') {
            let key = urlencoding_decode(key);
            let value = urlencoding_decode(value);
            map.insert(key, value);
        }
    }
    map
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
async fn serve_index(config: &DashboardConfig) -> Response<Full<Bytes>> {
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
    let html = format_html(config);
    Response::builder()
        .status(200)
        .header("Content-Type", "text/html; charset=utf-8")
        .body(Full::new(Bytes::from(html)))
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

async fn handle_request(
    req: Request<Incoming>,
    config: Arc<DashboardConfig>,
) -> Result<Response<Full<Bytes>>, hyper::Error> {
    use http_body_util::BodyExt;

    let path = req.uri().path();
    let method = req.method();

    match (method, path) {
        (&Method::GET, "/" | "/dashboard") => {
            Ok(serve_index(&config).await)
        }

        (&Method::GET, p) if p.starts_with("/assets/") => {
            Ok(serve_frontend_asset(p).await)
        }

        (&Method::GET, "/get-devices") => {
            let devices: Vec<_> = config
                .devices
                .iter()
                .map(|d| {
                    serde_json::json!({
                        "name": d.name,
                        "host": d.host,
                        "device_type": d.device_type.as_str(),
                    })
                })
                .collect();
            let json = serde_json::to_string(&devices).unwrap_or_else(|_| "[]".to_string());
            Ok(Response::builder()
                .status(200)
                .header("Content-Type", "application/json")
                .body(Full::new(Bytes::from(json)))
                .unwrap())
        }

        (&Method::POST, "/control") => {
            let body = req.collect().await?.to_bytes();
            let body_str = String::from_utf8_lossy(&body);
            let params = parse_form_data(&body_str);

            let host = params.get("host").map(|s| s.as_str()).unwrap_or("");
            let device_type = params.get("device_type").map(|s| s.as_str()).unwrap_or("bulb");
            let action = params.get("action").map(|s| s.as_str()).unwrap_or("");

            eprintln!("[/control] Request: {} {} at {}", action, device_type, host);

            let on = action == "on";

            match control_device(host, device_type, on).await {
                Ok(_) => {
                    eprintln!("[/control] Success: {} {} at {}", action, device_type, host);

                    // Update cache with new state
                    let new_state = match device_type {
                        "plug" => DeviceState::Plug { is_on: on },
                        "dimmer" => {
                            let brightness = if let Some(DeviceState::Dimmer { brightness, .. }) =
                                config.state_cache.lock().await.get(host) {
                                *brightness
                            } else {
                                0
                            };
                            DeviceState::Dimmer { is_on: on, brightness }
                        },
                        _ => {
                            // bulb
                            let brightness = if let Some(DeviceState::Bulb { brightness, .. }) =
                                config.state_cache.lock().await.get(host) {
                                *brightness
                            } else {
                                0
                            };
                            DeviceState::Bulb { is_on: on, brightness }
                        },
                    };
                    config.state_cache.lock().await.insert(host.to_string(), new_state);

                    Ok(Response::builder()
                        .status(200)
                        .body(Full::new(Bytes::from("OK")))
                        .unwrap())
                },
                Err(e) => {
                    eprintln!("[/control] Error: {} {} at {} - {}", action, device_type, host, e);
                    Ok(Response::builder()
                        .status(500)
                        .body(Full::new(Bytes::from(format!("Error: {}", e))))
                        .unwrap())
                },
            }
        }

        (&Method::POST, "/control-all") => {
            let body = req.collect().await?.to_bytes();
            let body_str = String::from_utf8_lossy(&body);
            let params = parse_form_data(&body_str);

            let action = params.get("action").map(|s| s.as_str()).unwrap_or("");
            let on = action == "on";

            let selected = config.selected_devices.lock().await;
            let all_selected = selected.is_empty();
            eprintln!("[/control-all] Request: {} all devices ({} total, {} selected, all_selected={})",
                action, config.devices.len(), selected.len(), all_selected);

            let mut errors = Vec::new();
            for device in &config.devices {
                // Skip unselected devices (unless no devices are selected, then affect all)
                if !all_selected && !selected.contains(&device.host) {
                    eprintln!("[/control-all]   Skipping unselected device '{}' at {}", device.name, device.host);
                    continue;
                }

                let device_type_str = device.device_type.as_str();
                match control_device(&device.host, device_type_str, on).await {
                    Ok(_) => {
                        eprintln!("[/control-all]   Success: {} {} '{}' at {}", action, device_type_str, device.name, device.host);

                        // Update cache with new state
                        let new_state = match device.device_type {
                            DeviceType::Plug => DeviceState::Plug { is_on: on },
                            DeviceType::Dimmer => {
                                let brightness = if let Some(DeviceState::Dimmer { brightness, .. }) =
                                    config.state_cache.lock().await.get(&device.host) {
                                    *brightness
                                } else {
                                    0
                                };
                                DeviceState::Dimmer { is_on: on, brightness }
                            },
                            DeviceType::Bulb => {
                                let brightness = if let Some(DeviceState::Bulb { brightness, .. }) =
                                    config.state_cache.lock().await.get(&device.host) {
                                    *brightness
                                } else {
                                    0
                                };
                                DeviceState::Bulb { is_on: on, brightness }
                            },
                        };
                        config.state_cache.lock().await.insert(device.host.clone(), new_state);
                    },
                    Err(e) => {
                        eprintln!("[/control-all]   Error: {} {} '{}' at {} - {}", action, device_type_str, device.name, device.host, e);
                        errors.push(format!("{}: {}", device.name, e));
                    }
                }
            }

            if errors.is_empty() {
                eprintln!("[/control-all] Complete: all devices succeeded");
                Ok(Response::builder()
                    .status(200)
                    .body(Full::new(Bytes::from("OK")))
                    .unwrap())
            } else {
                eprintln!("[/control-all] Complete: {} device(s) failed", errors.len());
                Ok(Response::builder()
                    .status(500)
                    .body(Full::new(Bytes::from(format!("Errors: {}", errors.join(", ")))))
                    .unwrap())
            }
        }

        (&Method::POST, "/set-brightness-all") => {
            let body = req.collect().await?.to_bytes();
            let body_str = String::from_utf8_lossy(&body);
            let params = parse_form_data(&body_str);

            let brightness_str = params.get("brightness").map(|s| s.as_str()).unwrap_or("50");
            let brightness: u32 = brightness_str.parse().unwrap_or(50).clamp(1, 100);

            match set_brightness_all(&config, brightness).await {
                Ok(_) => {
                    Ok(Response::builder()
                        .status(200)
                        .body(Full::new(Bytes::from("OK")))
                        .unwrap())
                },
                Err(e) => {
                    Ok(Response::builder()
                        .status(500)
                        .body(Full::new(Bytes::from(e)))
                        .unwrap())
                }
            }
        }

        (&Method::POST, "/set-color-all") => {
            let body = req.collect().await?.to_bytes();
            let body_str = String::from_utf8_lossy(&body);
            let params = parse_form_data(&body_str);

            let color_temp: u32 = params.get("color_temp")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let hue: u32 = params.get("hue")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
                .clamp(0, 360);
            let saturation: u32 = params.get("saturation")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
                .clamp(0, 100);
            let brightness: u32 = params.get("brightness")
                .and_then(|s| s.parse().ok())
                .unwrap_or(50)
                .clamp(1, 100);

            match set_color_all(&config, color_temp, hue, saturation, brightness).await {
                Ok(_) => {
                    Ok(Response::builder()
                        .status(200)
                        .body(Full::new(Bytes::from("OK")))
                        .unwrap())
                },
                Err(e) => {
                    Ok(Response::builder()
                        .status(500)
                        .body(Full::new(Bytes::from(e)))
                        .unwrap())
                }
            }
        }

        (&Method::GET, "/get-states") => {
            eprintln!("[/get-states] Returning cached device states");

            // Return cached states
            let states = config.state_cache.lock().await.clone();

            match serde_json::to_string(&states) {
                Ok(json) => {
                    Ok(Response::builder()
                        .status(200)
                        .header("Content-Type", "application/json")
                        .body(Full::new(Bytes::from(json)))
                        .unwrap())
                },
                Err(e) => {
                    Ok(Response::builder()
                        .status(500)
                        .body(Full::new(Bytes::from(format!("JSON error: {}", e))))
                        .unwrap())
                }
            }
        }

        (&Method::GET, "/sunset-status") => {
            let enabled = *config.sunset_enabled.lock().await;
            let override_val = *config.sunset_brightness_override.lock().await;
            let override_json = match override_val {
                Some(v) => v.to_string(),
                None => "null".to_string(),
            };
            let json = format!(r#"{{"enabled":{},"override":{}}}"#, enabled, override_json);

            Ok(Response::builder()
                .status(200)
                .header("Content-Type", "application/json")
                .body(Full::new(Bytes::from(json)))
                .unwrap())
        }

        (&Method::GET, "/sunset-timeline") => {
            let timeline_data = crate::auto::get_timeline_data();
            let json = serde_json::to_string(&timeline_data).unwrap();

            Ok(Response::builder()
                .status(200)
                .header("Content-Type", "application/json")
                .body(Full::new(Bytes::from(json)))
                .unwrap())
        }

        (&Method::POST, "/toggle-lock") => {
            let body = req.collect().await?.to_bytes();
            let body_str = String::from_utf8_lossy(&body);
            let params = parse_form_data(&body_str);

            let host = params.get("host").map(|s| s.as_str()).unwrap_or("");
            let mut locked = config.locked_devices.lock().await;

            let is_locked = if locked.contains(host) {
                locked.remove(host);
                eprintln!("[/toggle-lock] Unlocked device at {}", host);
                false
            } else {
                locked.insert(host.to_string());
                eprintln!("[/toggle-lock] Locked device at {}", host);
                true
            };

            let json = format!(r#"{{"locked":{}}}"#, is_locked);
            Ok(Response::builder()
                .status(200)
                .header("Content-Type", "application/json")
                .body(Full::new(Bytes::from(json)))
                .unwrap())
        }

        (&Method::GET, "/get-locks") => {
            let locked = config.locked_devices.lock().await;
            let hosts: Vec<&String> = locked.iter().collect();

            match serde_json::to_string(&hosts) {
                Ok(json) => {
                    Ok(Response::builder()
                        .status(200)
                        .header("Content-Type", "application/json")
                        .body(Full::new(Bytes::from(json)))
                        .unwrap())
                },
                Err(e) => {
                    Ok(Response::builder()
                        .status(500)
                        .body(Full::new(Bytes::from(format!("JSON error: {}", e))))
                        .unwrap())
                }
            }
        }

        (&Method::POST, "/toggle-select") => {
            let body = req.collect().await?.to_bytes();
            let body_str = String::from_utf8_lossy(&body);
            let params = parse_form_data(&body_str);

            let host = params.get("host").map(|s| s.as_str()).unwrap_or("");
            let mut selected = config.selected_devices.lock().await;

            let is_selected = if selected.contains(host) {
                selected.remove(host);
                eprintln!("[/toggle-select] Deselected device at {}", host);
                false
            } else {
                selected.insert(host.to_string());
                eprintln!("[/toggle-select] Selected device at {}", host);
                true
            };

            let json = format!(r#"{{"selected":{}}}"#, is_selected);
            Ok(Response::builder()
                .status(200)
                .header("Content-Type", "application/json")
                .body(Full::new(Bytes::from(json)))
                .unwrap())
        }

        (&Method::GET, "/get-selections") => {
            let selected = config.selected_devices.lock().await;
            let hosts: Vec<&String> = selected.iter().collect();

            match serde_json::to_string(&hosts) {
                Ok(json) => {
                    Ok(Response::builder()
                        .status(200)
                        .header("Content-Type", "application/json")
                        .body(Full::new(Bytes::from(json)))
                        .unwrap())
                },
                Err(e) => {
                    Ok(Response::builder()
                        .status(500)
                        .body(Full::new(Bytes::from(format!("JSON error: {}", e))))
                        .unwrap())
                }
            }
        }

        (&Method::POST, "/sunset-override") => {
            let body = req.collect().await?.to_bytes();
            let body_str = String::from_utf8_lossy(&body);
            let params = parse_form_data(&body_str);

            if params.get("clear").map(|s| s == "true").unwrap_or(false) {
                *config.sunset_brightness_override.lock().await = None;
                eprintln!("[/sunset-override] Cleared override");
                let json = r#"{"override":null}"#;
                Ok(Response::builder()
                    .status(200)
                    .header("Content-Type", "application/json")
                    .body(Full::new(Bytes::from(json)))
                    .unwrap())
            } else if let Some(brightness_str) = params.get("brightness") {
                let brightness: u32 = brightness_str.parse().unwrap_or(50).clamp(1, 100);
                *config.sunset_brightness_override.lock().await = Some(brightness);
                eprintln!("[/sunset-override] Set override to {}%", brightness);

                // Trigger an immediate update with the override
                let config_clone = config.clone();
                tokio::spawn(async move {
                    run_sunset_update(&config_clone).await;
                });

                let json = format!(r#"{{"override":{}}}"#, brightness);
                Ok(Response::builder()
                    .status(200)
                    .header("Content-Type", "application/json")
                    .body(Full::new(Bytes::from(json)))
                    .unwrap())
            } else {
                Ok(Response::builder()
                    .status(400)
                    .body(Full::new(Bytes::from("Missing brightness or clear parameter")))
                    .unwrap())
            }
        }

        (&Method::POST, "/sunset-toggle") => {
            let body = req.collect().await?.to_bytes();
            let body_str = String::from_utf8_lossy(&body);
            let params = parse_form_data(&body_str);

            let enable = params.get("enable").map(|s| s == "true").unwrap_or(false);

            eprintln!("[/sunset-toggle] Request: enable={}", enable);

            if enable {
                // Run update immediately
                let success = run_sunset_update(&config).await;

                if !success {
                    eprintln!("[/sunset-toggle] Initial update failed, not enabling sunset mode");
                    Ok(Response::builder()
                        .status(500)
                        .body(Full::new(Bytes::from("Sway not active or update failed")))
                        .unwrap())
                } else {
                    // Spawn background task
                    let config_clone = config.clone();
                    let handle = tokio::spawn(async move {
                        loop {
                            tokio::time::sleep(std::time::Duration::from_secs(5 * 60)).await;

                            // Check if still enabled
                            let enabled = *config_clone.sunset_enabled.lock().await;
                            if !enabled {
                                eprintln!("[sunset-auto] Sunset disabled, stopping task");
                                break;
                            }

                            let success = run_sunset_update(&config_clone).await;
                            if !success {
                                eprintln!("[sunset-auto] Update failed, disabling sunset mode");
                                *config_clone.sunset_enabled.lock().await = false;
                                break;
                            }
                        }
                    });

                    // Store the task handle
                    *config.sunset_task.lock().await = Some(handle);
                    *config.sunset_enabled.lock().await = true;

                    eprintln!("[/sunset-toggle] Sunset mode enabled with background task");

                    Ok(Response::builder()
                        .status(200)
                        .body(Full::new(Bytes::from("OK")))
                        .unwrap())
                }
            } else {
                // Disable sunset mode
                *config.sunset_enabled.lock().await = false;
                *config.sunset_brightness_override.lock().await = None;

                // Abort the background task if it exists
                if let Some(handle) = config.sunset_task.lock().await.take() {
                    handle.abort();
                    eprintln!("[/sunset-toggle] Background task aborted");
                }

                eprintln!("[/sunset-toggle] Sunset mode disabled");

                Ok(Response::builder()
                    .status(200)
                    .body(Full::new(Bytes::from("OK")))
                    .unwrap())
            }
        }

        _ => {
            Ok(Response::builder()
                .status(404)
                .body(Full::new(Bytes::from("Not found")))
                .unwrap())
        }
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
