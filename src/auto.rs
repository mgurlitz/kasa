use chrono::{Local, NaiveTime, Timelike, DateTime, Duration};

struct LightController {
    min_brightness: f64,
    max_brightness: f64,
    brightness_mode_time_dark: Duration,
    brightness_mode_time_light: Duration,
    min_color_temp: i32,
    max_color_temp: i32,
    sleep_color_temp: i32,
    adapt_until_sleep: bool,
    latitude: f64,
    longitude: f64,
}

enum SunEvent {
    Sunrise,
    Sunset,
}

fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value < min { min }
    else if value > max { max }
    else { value }
}

fn scaled_tanh(
    x: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
    y_min: f64,
    y_max: f64,
) -> f64 {
    // Map x from [x1..x2] range through tanh curve scaled to [y1..y2], then scale to [y_min..y_max]
    // Normalize x to [-1..1]
    let normalized_x = ((x - x1) / (x2 - x1)) * 2.0 - 1.0;
    // tanh output ranges roughly from -1 to 1, so scale to [y1..y2]
    let tanh_val = normalized_x.tanh();
    
    // First scale tanh from [-1..1] => [y1..y2]
    let y_range = y2 - y1;
    let scaled_y = y1 + (tanh_val + 1.0) / 2.0 * y_range;
    
    // Then scale from [y1..y2] to final [y_min..y_max]
    y_min + (scaled_y - y1) * (y_max - y_min) / y_range
}

fn round_to_nearest_5(x: i32) -> i32 {
    ((x + 2) / 5) * 5
}

impl LightController {
    fn new() -> Self {
        LightController {
            min_brightness: 0.05,
            max_brightness: 1.0,
            brightness_mode_time_dark: Duration::seconds(30 * 60),  // 30 minutes fading into dark
            brightness_mode_time_light: Duration::seconds(30 * 60), // 30 minutes fading into light
            min_color_temp: 2700,
            max_color_temp: 6500,
            sleep_color_temp: 2000,
            adapt_until_sleep: true,
            latitude: 47.6062,   // Seattle latitude
            longitude: -122.3321, // Seattle longitude
        }
    }
    
    fn brightness_pct_tanh(&self, dt: DateTime<Local>) -> f64 {
        let date = dt.date_naive();
        let (sunrise, sunset) = match self.sunrise_sunset_times(date) {
            Some(times) => times,
            None => {
                // If no sunrise/sunset (e.g. polar day/night), fallback to fixed
                eprintln!("Failed to get sunrise times");
                (NaiveTime::from_hms_opt(6, 0, 0).unwrap(), NaiveTime::from_hms_opt(21, 0, 0).unwrap())
            }
        };

        // The rest of your function replaces self.sunrise and self.sunset with these times.
        // Repeat the logic with the newly found sunrise and sunset

        let time = dt.time();
        let seconds_since_midnight = |t: NaiveTime| t.num_seconds_from_midnight() as i64;

        let dt_seconds = seconds_since_midnight(time);
        let sunrise_seconds = seconds_since_midnight(sunrise);
        let sunset_seconds = seconds_since_midnight(sunset);

        // For simplicity, define which event is closer by absolute difference
        let diff_sunrise = (dt_seconds - sunrise_seconds).abs();
        let diff_sunset = (dt_seconds - sunset_seconds).abs();

        let (event, ts_event) = if diff_sunrise < diff_sunset {
            (SunEvent::Sunrise, sunrise_seconds)
        } else {
            (SunEvent::Sunset, sunset_seconds)
        };

        let dark = self.brightness_mode_time_dark.num_seconds() as f64;
        let light = self.brightness_mode_time_light.num_seconds() as f64;

        let seconds_offset = (dt_seconds - ts_event) as f64;

        match event {
            SunEvent::Sunrise => {
                let brightness = scaled_tanh(
                    seconds_offset,
                    -dark,
                    light,
                    0.05,
                    0.95,
                    self.min_brightness,
                    self.max_brightness,
                );
                clamp(brightness, self.min_brightness, self.max_brightness)
            }
            SunEvent::Sunset => {
                let brightness = scaled_tanh(
                    seconds_offset,
                    dark,
                    -light,
                    0.05,
                    0.95,
                    self.min_brightness,
                    self.max_brightness,
                );
                clamp(brightness, self.min_brightness, self.max_brightness)
            }
        }
    }

    /// `sun_position` is float from -1.0 (midnight) to +1.0 (noon),
    /// simplified as per your design.
    fn color_temp_kelvin(&self, sun_position: f64) -> i32 {
        if sun_position > 0.0 {
            let delta = (self.max_color_temp - self.min_color_temp) as f64;
            let ct = (delta * sun_position) + (self.min_color_temp as f64);
            round_to_nearest_5(ct.round() as i32)
        } else if sun_position == 0.0 || !self.adapt_until_sleep {
            self.min_color_temp
        } else if self.adapt_until_sleep && sun_position < 0.0 {
            let delta = (self.min_color_temp - self.sleep_color_temp).abs() as f64;
            let ct = (delta * (1.0 + sun_position.abs())) + (self.sleep_color_temp as f64);
            round_to_nearest_5(ct.round() as i32)
        } else {
            panic!("Should not happen");
        }
    }

    fn sunrise_sunset_times(&self, date: chrono::NaiveDate) -> Option<(NaiveTime, NaiveTime)> {
        let day = sunrise::SolarDay::new(
            sunrise::Coordinates::new(self.latitude, self.longitude).unwrap(),
            date);
        let (sunrise_utc, sunset_utc) = (
            day.event_time(sunrise::SolarEvent::Sunrise),
            day.event_time(sunrise::SolarEvent::Sunset));

        // Convert DateTime<Utc> --> Local and extract NaiveTime
        let sunrise_local = sunrise_utc?.with_timezone(&Local).time();
        let sunset_local = sunset_utc?.with_timezone(&Local).time();
        Some((sunrise_local, sunset_local))
    }
}

pub fn run() -> (f64, i32) {
    let controller = LightController::new();

    let now = Local::now();

    let brightness = controller.brightness_pct_tanh(now);
    // println!("Brightness: {:.2}", brightness);

    let date = now.date_naive();
    let (sunrise, sunset) = controller.sunrise_sunset_times(date)
        .unwrap_or((NaiveTime::from_hms_opt(6,0,0).unwrap(), NaiveTime::from_hms_opt(21,0,0).unwrap()));

    // For example, calculate sun_position:
    // Simplify: if time between 06:00 to 21:00 map linearly 0 -> 1 sunlight position for the day
    let current_sec = now.time().num_seconds_from_midnight() as i64;
    let sunrise_sec = sunrise.num_seconds_from_midnight() as i64;
    let sunset_sec = sunset.num_seconds_from_midnight() as i64;

    let sun_position = if current_sec < sunrise_sec {
        -1.0 + (current_sec as f64) / (sunrise_sec as f64)
    } else if current_sec > sunset_sec {
        -((current_sec as f64 - sunset_sec as f64) / ((24*3600 - sunset_sec) as f64))
    } else {
        let day_length = (sunset_sec - sunrise_sec) as f64;
        let seconds_since_sunrise = (current_sec - sunrise_sec) as f64;
        let normalized = seconds_since_sunrise / day_length;
        1.0 - ((normalized - 0.5).abs() * 2.0)
    };

    let color_temp = controller.color_temp_kelvin(sun_position);
    // println!("Color temp: {}K", color_temp);
    (brightness, color_temp)
}

pub fn get_timeline_data() -> serde_json::Value {
    let controller = LightController::new();
    let now = Local::now();
    let date = now.date_naive();

    let (sunrise, sunset) = controller.sunrise_sunset_times(date)
        .unwrap_or((NaiveTime::from_hms_opt(6,0,0).unwrap(), NaiveTime::from_hms_opt(21,0,0).unwrap()));

    // Generate brightness values for every hour
    let mut brightness_points = Vec::new();
    for hour in 0..24 {
        let time = NaiveTime::from_hms_opt(hour, 0, 0).unwrap();
        let dt = date.and_time(time).and_local_timezone(Local).unwrap();
        let brightness = controller.brightness_pct_tanh(dt);
        brightness_points.push((hour, (brightness * 100.0).round() as u32));
    }

    let current_brightness = controller.brightness_pct_tanh(now);
    let current_hour = now.hour();
    let current_minute = now.minute();

    serde_json::json!({
        "current_brightness": (current_brightness * 100.0).round() as u32,
        "current_hour": current_hour,
        "current_minute": current_minute,
        "sunrise_hour": sunrise.hour(),
        "sunrise_minute": sunrise.minute(),
        "sunset_hour": sunset.hour(),
        "sunset_minute": sunset.minute(),
        "brightness_curve": brightness_points,
    })
}
