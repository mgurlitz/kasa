use clap::{Parser, Subcommand};
use kasa::kasa_protocol;
use tokio::io::AsyncReadExt;

#[derive(Parser)]
#[clap(author = "Michael Gurlitz", version, about)]
struct Args {
    #[arg(short, long, default_value = "")]
    address: String,

    #[arg(short, long, value_delimiter = ',', num_args = 0..)]
    port: Vec<u32>,

    #[arg(short, long)]
    verbose: bool,

    #[arg(short, long)]
    plug: bool,

    #[clap(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Get {},

    Set {
        #[arg(short, long)]
        brightness: Option<u32>,

        #[arg(short, long)]
        color_temp: Option<u32>,

        #[arg(short, long)]
        hue: Option<u32>,

        #[arg(short, long)]
        saturation: Option<u32>,

        #[arg(short, long)]
        mode: Option<String>,

        #[arg(short, long)]
        on_off: Option<u32>,
    },

    On {},
    Off {},
    Toggle {},

    Auto {
        #[arg(long = "loop")]
        run_loop: bool
    },

    Dashboard {
        #[arg(long, default_value = "8080")]
        port: u16,

        #[arg(long, default_value = "")]
        bulbs: String,

        #[arg(long, default_value = "")]
        plugs: String,

        #[arg(long, default_value = "")]
        dimmers: String,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    match args.command {
        Commands::Auto { run_loop } => {
            loop {
                if !kasa::sway::check().await? {
                    break
                }

                let (brightness, color_temp) = kasa::auto::run();
                if args.verbose {
                    println!("Brightness: {:.2}", brightness);
                    println!("Color temp: {}K", color_temp);
                }

                for port in &args.port {
                    let mut stream = tokio::net::TcpStream::connect(format!("{}:{}", args.address, port)).await?;
                    let target = kasa_protocol::LightState {
                        brightness: Some((brightness * 100.0) as u32),
                        color_temp: Some(color_temp as u32),
                        err_code: Some(0),
                        hue: Some(0),
                        mode: Some("normal".to_string()),
                        on_off: Some(1),
                        saturation: Some(0),
                    };
                    for n in 0..3 {
                        let state = kasa_protocol::set_light_state(&mut stream, &target).await?;
                        if state == target {
                            break
                        }
                    }
                }

                if !run_loop {
                    break
                } else {
                    tokio::time::sleep(std::time::Duration::from_secs(5 * 60)).await;
                }
            }

            return Ok(())
        },
        Commands::Dashboard { port, bulbs, plugs, dimmers } => {
            kasa::dashboard::run(port, &bulbs, &plugs, &dimmers).await?;
            return Ok(())
        },
        _ => {}
    }

    for port in args.port {
        let mut stream = tokio::net::TcpStream::connect(format!("{}:{}", args.address, port)).await?;

        if args.plug {
            let state = match args.command {
                Commands::Get {} => {
                    let state = kasa_protocol::get_outlet_state(&mut stream).await?;
                    dbg!(&state);
                    state
                },

                Commands::Set { brightness, color_temp, hue, saturation, ref mode, on_off } => {
                    kasa_protocol::set_outlet_state(&mut stream, on_off.unwrap() == 1).await?
                },

                Commands::Toggle {} => {
                    let state = kasa_protocol::get_outlet_state(&mut stream).await?;
                    kasa_protocol::set_outlet_state(&mut stream, !state).await?
                }

                Commands::On {} => {
                    kasa_protocol::set_outlet_state(&mut stream, true).await?
                },

                Commands::Off {} => {
                    kasa_protocol::set_outlet_state(&mut stream, false).await?
                },

                Commands::Auto { run_loop: _} => {
                    continue
                },

                Commands::Dashboard { port: _, bulbs: _, plugs: _, dimmers: _ } => {
                    continue
                }
            };
            if args.verbose {
                dbg!(state);
            }

        } else {
            let state = match args.command {
                Commands::Get {} => {
                    let state = kasa_protocol::get_light_state(&mut stream).await?;
                    dbg!(&state);
                    state
                },

                Commands::Set { brightness, color_temp, hue, saturation, ref mode, on_off } => {
                    kasa_protocol::set_light_state(&mut stream, &kasa_protocol::LightState {
                        brightness,
                        color_temp,
                        err_code: None,
                        hue,
                        mode: mode.clone(),
                        on_off,
                        saturation,
                    }).await?
                },

                Commands::Toggle {} => {
                    let state = kasa_protocol::get_light_state(&mut stream).await?;
                    kasa_protocol::set_light_state(&mut stream, &kasa_protocol::LightState {
                        brightness: None,
                        color_temp: None,
                        err_code: None,
                        hue: None,
                        mode: None,
                        on_off: Some(state.on_off.unwrap() ^ 1),
                        saturation: None,
                    }).await?
                }

                Commands::On {} => {
                    kasa_protocol::set_light_state(&mut stream, &kasa_protocol::LightState {
                        brightness: None,
                        color_temp: None,
                        err_code: None,
                        hue: None,
                        mode: None,
                        on_off: Some(1),
                        saturation: None,
                    }).await?
                },

                Commands::Off {} => {
                    kasa_protocol::set_light_state(&mut stream, &kasa_protocol::LightState {
                        brightness: None,
                        color_temp: None,
                        err_code: None,
                        hue: None,
                        mode: None,
                        on_off: Some(0),
                        saturation: None,
                    }).await?
                },

                Commands::Auto { run_loop: _} => {
                    continue
                },

                Commands::Dashboard { port: _, bulbs: _, plugs: _, dimmers: _ } => {
                    continue
                }
            };
            if args.verbose {
                dbg!(state);
            }
        }
    }

    Ok(())
}
