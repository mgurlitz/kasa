# kasa

A Rust CLI for controlling TP-Link Kasa smart bulbs and plugs over the local network. Features include direct device control, a web dashboard, and automatic sunset-adaptive lighting.

## Features

- Direct control of Kasa bulbs (brightness, color, temperature) and plugs (on/off)
- Web dashboard for controlling multiple devices
- Automatic sunset-adaptive lighting that adjusts brightness and color temperature based on time of day

## Implementation

Uses direct TCP connections to Kasa devices on the local network. Commands are sent as JSON payloads encrypted with a simple XOR cipher (key 171, where each encrypted byte becomes the key for the next byte).

## Protocol

The Kasa protocol uses a 4-byte big-endian length prefix followed by XOR-encrypted JSON:

```rust
// Encrypt and send
let encrypted = encrypt(json_command, include_length: true);
stream.write(&encrypted).await?;

// Receive and decrypt
let length = read_u32_be().await?;
let encrypted_response = read_exact(length).await?;
let json_response = decrypt(&encrypted_response);
```

Commands are JSON objects with service/command structure:
```json
{"smartlife.iot.smartbulb.lightingservice": {"transition_light_state": {"brightness": 75}}}
{"system": {"set_relay_state": {"state": 1}}}
```

## CLI Usage

### Basic Commands

**Control a single device:**
```bash
# Get current state
kasa -a 192.168.1.10 -p 9999 get

# Turn on/off
kasa -a 192.168.1.10 -p 9999 on
kasa -a 192.168.1.10 -p 9999 off
kasa -a 192.168.1.10 -p 9999 toggle

# Set brightness (1-100)
kasa -a 192.168.1.10 -p 9999 set -b 75

# Set color temperature (Kelvin)
kasa -a 192.168.1.10 -p 9999 set -c 3500

# Set color (HSV: hue 0-360, saturation 0-100)
kasa -a 192.168.1.10 -p 9999 set -h 240 -s 100

# Combine parameters
kasa -a 192.168.1.10 -p 9999 set -b 50 -c 2700
```

**Control multiple devices:**
```bash
# Send command to multiple ports
kasa -a 192.168.1.10 -p 9999,9998,9997 on
```

**Control plugs:**
```bash
# Use --plug flag for outlet devices
kasa -a 192.168.1.10 -p 9999 --plug on
kasa -a 192.168.1.10 -p 9999 --plug toggle
```

### Sunset Auto Mode

Automatically adjusts bulb brightness and color temperature based on sunrise/sunset times:

```bash
# Run once (good for testing)
kasa -a 192.168.1.10 -p 9999 auto

# Run continuously (updates every 5 minutes)
kasa -a 192.168.1.10 -p 9999 auto --loop

# Control multiple bulbs
kasa -a 192.168.1.10 -p 9999,9998,9997 auto --loop
```

**How it works:**
- Calculates sunrise/sunset times based on your coordinates (hardcoded: Seattle)
- Brightness follows a tanh curve around sunrise/sunset for smooth transitions
  - 30 minutes before/after sunrise: gradual fade from min to max brightness
  - 30 minutes before/after sunset: gradual fade from max to min brightness
- Color temperature adapts to sun position:
  - Peak sun (noon): 6500K (cool white)
  - Sunrise/sunset: 2700K (warm white)
  - Night: continues warming to 2000K (very warm)
- Only runs when Sway window manager is active (checks for socket)
- Updates every 5 minutes in loop mode

### Dashboard

Web-based control panel for managing multiple devices:

```bash
# Basic usage
kasa dashboard --port 8080 \
  --bulbs "Desk=192.168.1.10:9999,Ceiling=192.168.1.11:9999" \
  --plugs "Fan=192.168.1.12:9999"
```

**Device format:**
- Format: `name=host:port,name2=host2:port2`
- Name: Display name for the device
- Host: IP address
- Port: Device port (usually 9999)

**Dashboard features:**
- Individual device on/off controls with live status
- "All On" / "All Off" buttons
- Brightness slider for all bulbs (1-100%)
- Brightness presets (1%, 25%, 50%, 75%, 100%)
- Color presets (Yellow, Red, White, Blue, Green, Purple, Orange)
- Sunset auto mode toggle (enables automatic sunset-adaptive lighting)
- Auto-refreshing state display

**Making your own dashboard:**

The dashboard is a single-file web server that serves an embedded HTML/CSS/JS interface. To customize:

1. **Add devices:** Modify the command-line arguments:
```bash
kasa dashboard --port 8080 \
  --bulbs "Living Room=192.168.1.10:9999,Bedroom=192.168.1.11:9999" \
  --plugs "Coffee Maker=192.168.1.12:9999,Lamp=192.168.1.13:9999"
```

2. **Customize colors:** Edit the color preset buttons in `src/dashboard.rs` around line 553:
```javascript
// Change hue (0-360) and saturation (0-100) values
<button class="btn-color-preset btn-color-yellow" onclick="setColorPreset(0, 348, 60)">
```

3. **Add new features:** The dashboard uses simple HTTP endpoints:
   - `GET /` - Returns the HTML interface
   - `POST /control` - Control single device (params: host, is_plug, action)
   - `POST /control-all` - Control all devices (params: action)
   - `POST /set-brightness-all` - Set brightness for all bulbs (params: brightness)
   - `POST /set-color-all` - Set color for all bulbs (params: color_temp, hue, saturation, brightness)
   - `GET /get-states` - Get cached device states (returns JSON)
   - `POST /sunset-toggle` - Enable/disable sunset mode (params: enable)
   - `GET /sunset-status` - Get sunset mode status (returns JSON)

4. **Sunset auto in dashboard:**
   - Click "Sunset On" to enable automatic lighting
   - Runs immediately, then updates every 5 minutes
   - Automatically disables if Sway is not active
   - Dashboard polls for state updates every 30 seconds while active
   - Click "Sunset Off" to disable

5. **Run on startup:** Create a systemd service or add to your window manager config:
```bash
# Example for sway config
exec kasa dashboard --port 8080 --bulbs "..." --plugs "..."
```

## Building

```bash
# Development with Nix
nix develop
cargo build

# Or directly with Nix
nix build
```

## License

Licensed under your preferred terms (see LICENSE file).
