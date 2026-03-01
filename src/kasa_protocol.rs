use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Default, Debug, Deserialize, PartialEq, Serialize)]
pub struct LightState {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_temp: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_code: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hue: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_off: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saturation: Option<u32>,
}

#[derive(Default, Debug, Deserialize)]
pub struct System {
    /*
    sw_ver: String,
    hw_ver: String,
    model: String,
    device_id: String,
    oem_id: String,
    hw_id: String,
    rssi: i32,
    latitude_i: i32,
    longitude_i: i32,
    alias: String,
    status: String,
    obd_src: String,
    mic_type: String,
    feature: String,
    mac: String,
    updating: u8,
    led_off: u8,
    */
    relay_state: u8,
    /*
    on_time: u32,
    icon_hash: String,
    dev_name: String,
    active_mode: String,
    next_action: NextAction,
    err_code: i32,
    */
}


// https://github.com/softScheck/tplink-smartplug/blob/master/tplink_smartplug.py#L70
pub fn encrypt(input: &str, inc_len: bool) -> Vec<u8> {
    let mut key = 171; //just the initial key
    let mut result: Vec<u8> = vec![];

    //the same xor is used for both discovery and the protocol
    //discovery lacks it, so we'll just switch here
    if inc_len {
        for octet in (input.len() as u32).to_be_bytes() {
            result.push(octet);
        }
    }

    for c in input.bytes() {
        let a = key ^ c;
        key = a;
        result.push(a);
    }
    return result;
}

pub fn decrypt(input: &Vec<u8>) -> String {
    let mut key = 171;
    let mut result = String::new();

    for c in input {
        let a = key ^ *c;
        key = *c;
        result.push(a as char);
    }

    return result;
}

pub async fn read_kasa_resp(stream: &mut tokio::net::TcpStream) -> Result<Vec<u8>> {
    let mut len = [0u8; 4];
    let _ = stream.read_exact(&mut len).await; //TODO: add a timeout here and return an option or result
    let len: usize = u32::from_be_bytes(len).try_into().unwrap();
    // println!("resp len: {}", len);

    let mut recv: Vec<u8> = vec![];
    let mut rx_bytes = [0u8; 256];
    loop {
        let bytes_read = match stream.read(&mut rx_bytes).await {
            Ok(bytes) => bytes,
            Err(err) => {
                println!("stream.read failed, err: {:}", err);
                return Err(anyhow!("stream read error: {:?}", err));
            }
        };

        recv.extend_from_slice(&rx_bytes[..bytes_read]);
        if recv.len() >= len {
            break;
        }
    }
    return Ok(recv);
}

pub async fn send_kasa_cmd(stream: &mut tokio::net::TcpStream, cmd: &str) -> anyhow::Result<()> {
    let cmd = encrypt(cmd, true);
    stream.write(&cmd).await?;
    Ok(())
}

pub async fn get_outlet_state(stream: &mut tokio::net::TcpStream) -> Result<bool> {
    let svc = "system";
    let cmd = "get_sysinfo";

    let js = json!({svc: {cmd: null}}).to_string();
    send_kasa_cmd(stream, &js).await;

    let resp = &decrypt(&read_kasa_resp(stream).await.unwrap());
    let resp: Value = serde_json::from_str(&resp)?;
    let state: System = serde_json::from_value(resp[svc][cmd].clone())?;
    return Ok(state.relay_state == 1)
}

pub async fn get_light_state(stream: &mut tokio::net::TcpStream) -> Result<LightState> {
    let svc = "smartlife.iot.smartbulb.lightingservice";
    let cmd = "get_light_state";

    let js = json!({svc: {cmd: null}}).to_string();
    send_kasa_cmd(stream, &js).await;

    let resp = &decrypt(&read_kasa_resp(stream).await.unwrap());
    let resp: Value = serde_json::from_str(&resp)?;
    let state = serde_json::from_value(resp[svc][cmd].clone())?;
    return Ok(state)
}

pub async fn set_outlet_state(
    stream: &mut tokio::net::TcpStream,
    state: bool) -> Result<bool> {
    let svc = "system";
    let cmd = "set_relay_state";
    let js = json!({svc: {cmd: {"state": state}}}).to_string();
    send_kasa_cmd(stream, &js).await;
    let _resp = &decrypt(&read_kasa_resp(stream).await.unwrap());
    // let resp: Value = serde_json::from_str(&resp)?;
    // let state = serde_json::from_value(resp[svc][cmd].clone())?;
    return Ok(state)
}

pub async fn set_light_state(
    stream: &mut tokio::net::TcpStream,
    state: &LightState) -> Result<LightState> {
    let svc = "smartlife.iot.smartbulb.lightingservice";
    let cmd = "transition_light_state";
    let js = json!({svc: {cmd: state}}).to_string();
    send_kasa_cmd(stream, &js).await;
    let resp: Value = serde_json::from_str(&decrypt(&read_kasa_resp(stream).await.unwrap()))?;
    let state = serde_json::from_value(resp[svc][cmd].clone())?;
    return Ok(state)
}
