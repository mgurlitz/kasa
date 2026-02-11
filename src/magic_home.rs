use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |acc, &b| acc.wrapping_add(b))
}

pub async fn set_on(stream: &mut TcpStream, on: bool) -> anyhow::Result<()> {
    let cmd = if on { 0x23 } else { 0x24 };
    let payload = [0x71, cmd, 0x0f];
    let sum = checksum(&payload);
    let packet = [payload[0], payload[1], payload[2], sum];
    stream.write_all(&packet).await?;
    stream.flush().await?;
    Ok(())
}

pub async fn set_brightness(stream: &mut TcpStream, brightness: u8) -> anyhow::Result<()> {
    let n = brightness.clamp(0, 100);
    let payload = [0x31, n, n, n, n, 0xF0, 0x0F];
    let sum = checksum(&payload);
    let mut packet = Vec::with_capacity(8);
    packet.extend_from_slice(&payload);
    packet.push(sum);
    stream.write_all(&packet).await?;
    stream.flush().await?;
    Ok(())
}
