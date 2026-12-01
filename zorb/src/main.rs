use clap::{Parser, Subcommand};
use color_eyre::{
    eyre::{eyre, Context},
    Result,
};
use orb_build_info::{make_build_info, BuildInfo};
use orb_info::OrbId;
use std::{net::IpAddr, process::Stdio, str::FromStr, time::Duration};
use tokio::process::Command;
use zenorb::{zenoh::bytes::Encoding, Zenorb};
use zorb::{color, Example};

const BUILD_INFO: BuildInfo = make_build_info!();

#[derive(Parser)]
#[command(version = BUILD_INFO.version, about)]
struct Cli {
    /// Port to connect to
    #[arg(short, long)]
    #[cfg_attr(not(target_os = "android"), arg(default_value = "7447"))]
    port: Option<u16>,

    /// Remote IP address to connect to (defaults to 127.0.0.1)
    #[arg(short, long)]
    remote: Option<IpAddr>,

    /// Orb ID (e.g, 74471234)
    #[arg(short, long)]
    orb_id: Option<String>,

    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Publish a message to a key expression
    #[command(visible_alias = "p")]
    Pub {
        /// The key expression to publish to
        keyexpr: String,
        /// The payload to publish
        payload: String,
    },

    /// Subscribe to a key expression
    #[command(visible_alias = "s")]
    Sub {
        /// The key expression to subscribe to
        keyexpr: String,
    },

    /// Query a key expression
    #[command(visible_alias = "q")]
    Query {
        /// The key expression to query
        keyexpr: String,
        /// Optional payload
        payload: Option<String>,
    },

    /// Query a liveliness token.
    /// Assumed to be `<orb_id>/<name>`
    #[command(visible_alias = "l")]
    Live {
        /// The name of the service registered in Zenoh
        name: String,
        timeout: Option<u64>,
    },

    /// Execute a command when a message is received
    #[command(trailing_var_arg = true)]
    When {
        /// The key expression to subscribe to
        keyexpr: String,
        /// The command to execute
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    color_eyre::install()?;

    let cli = Cli::parse();

    let orb_id = match cli.orb_id {
        Some(oid) => OrbId::from_str(&oid).wrap_err("failed to parse orb id")?,
        None => OrbId::read().await.wrap_err("could not read orb id")?,
    };

    let port = cli.port.unwrap_or(7447);
    let mut cfg = zenorb::client_cfg(port);

    if cfg!(target_os = "android") && cli.remote.is_none() && cli.port.is_none() {
        let endpoint = "unixsock-stream//dev/socket/zenohd/zenohd.sock";
        cfg.insert_json5(
            "connect/endpoints",
            &serde_json::json!([endpoint]).to_string(),
        )
        .map_err(|error| eyre!("failed to set Zenoh endpoint {endpoint}: {error}"))?;

        println!("connecting to zenoh on {endpoint} with orbid {orb_id}");
    } else {
        let host = cli
            .remote
            .map(|ip| ip.to_string())
            .unwrap_or_else(|| "127.0.0.1".to_string());

        println!(
            "connecting to zenoh on {}:{} with orbid {}",
            host, port, orb_id
        );
    }

    if let Some(remote) = &cli.remote {
        cfg.insert_json5("connect/endpoints", &format!(r#"["tcp/{remote}:{port}"]"#))
            .unwrap();
    }

    let zenorb = Zenorb::from_cfg(cfg)
        .orb_id(orb_id)
        .with_name("zorb")
        .await?;

    match cli.command {
        Cmd::Pub { keyexpr, payload } => {
            let (payload, encoding) = match keyexpr.as_str() {
                "examplefoo" => {
                    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&Example::Foo)?;
                    (bytes.to_vec(), Encoding::ZENOH_BYTES)
                }

                "examplebar" => {
                    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&Example::Bar)?;
                    (bytes.to_vec(), Encoding::ZENOH_BYTES)
                }

                _ => (payload.as_bytes().to_vec(), Encoding::TEXT_PLAIN),
            };

            zenorb
                .session()
                .put(format!("{}/{keyexpr}", zenorb.orb_id()), payload)
                .encoding(encoding)
                .await
                .map_err(|e| eyre!("{e}"))?;

            println!("published to {keyexpr} successfully");
        }

        Cmd::Sub { keyexpr } => {
            println!("{} :: subscribing to {keyexpr}", color::timestamp());

            let rx = zenorb
                .declare_subscriber(&keyexpr)
                .await
                .map_err(|e| eyre!("{e}"))?;

            while let Ok(sample) = rx.recv_async().await {
                match sample.encoding() {
                    &Encoding::TEXT_PLAIN => {
                        let txt = sample.payload().try_to_string()?;
                        println!(
                            "{} {} :: {txt}",
                            color::timestamp(),
                            color::key_expr(sample.key_expr())
                        );
                    }

                    &Encoding::TEXT_JSON | &Encoding::APPLICATION_JSON => {
                        let txt = sample.payload().try_to_string()?;
                        println!(
                            "{} {} :: {}",
                            color::timestamp(),
                            color::key_expr(sample.key_expr()),
                            color::json(&txt)
                        );
                    }

                    &Encoding::ZENOH_BYTES => {
                        println!(
                            "{} {} :: could not deserialize",
                            color::timestamp(),
                            color::key_expr(sample.key_expr())
                        );
                    }

                    other => {
                        println!(
                            "{} :: received message with unsupported encoding {other}",
                            color::timestamp()
                        )
                    }
                }
            }
        }

        Cmd::Query { keyexpr, payload } => {
            println!("{} :: querying {keyexpr}", color::timestamp());

            let rx = zenorb
                .get(&keyexpr)
                .payload(payload.unwrap_or_default())
                .await
                .map_err(|e| eyre!("{e}"))?;

            loop {
                let reply = match rx.recv_async().await {
                    Err(e) => {
                        println!("{} :: query ended with: \"{e}\"", color::timestamp());
                        break;
                    }

                    Ok(reply) => reply,
                };

                let result = reply.into_result();

                let (encoding, payload) = match &result {
                    Ok(v) => (v.encoding(), v.payload()),
                    Err(e) => (e.encoding(), e.payload()),
                };

                match encoding {
                    &Encoding::TEXT_PLAIN => {
                        let txt = payload.try_to_string()?;
                        println!(
                            "{} {} :: {txt}",
                            color::timestamp(),
                            color::key_expr(&keyexpr)
                        );
                    }

                    &Encoding::TEXT_JSON | &Encoding::APPLICATION_JSON => {
                        let txt = payload.try_to_string()?;
                        println!(
                            "{} {} :: {}",
                            color::timestamp(),
                            color::key_expr(&keyexpr),
                            color::json(&txt)
                        );
                    }

                    &Encoding::ZENOH_BYTES => {
                        println!(
                            "{} {} :: could not deserialize",
                            color::timestamp(),
                            color::key_expr(&keyexpr)
                        );
                    }

                    other => {
                        println!(
                            "{} :: received message with unsupported encoding {other}",
                            color::timestamp()
                        )
                    }
                }
            }
        }

        Cmd::Live { name, timeout } => {
            let name = format!("{}/{name}", zenorb.orb_id());

            let _ = zenorb
                .session()
                .liveliness()
                .get(&name)
                .timeout(Duration::from_secs(timeout.unwrap_or(3)))
                .await
                .map_err(|e| eyre!("{e}"))?
                .recv_async()
                .await
                .map_err(|e| eyre!("{e}"))?;

            println!(
                "{} {} :: liveliness token received",
                color::timestamp(),
                color::key_expr(name)
            );
        }

        Cmd::When { keyexpr, command } => {
            let command = command.join(" ");
            println!("Subscribing to {keyexpr}");

            let rx = zenorb
                .declare_subscriber(&keyexpr)
                .await
                .map_err(|e| eyre!("{e}"))?;

            while let Ok(sample) = rx.recv_async().await {
                match sample.encoding() {
                    &Encoding::TEXT_PLAIN | &Encoding::TEXT_JSON => {
                        let txt = sample.payload().try_to_string()?;
                        let cmd = command.replace("%s%", &txt);

                        Command::new("/usr/bin/env")
                            .arg("bash")
                            .arg("-c")
                            .arg(cmd)
                            .stdout(Stdio::inherit())
                            .stderr(Stdio::inherit())
                            .status()
                            .await?;
                    }

                    &Encoding::ZENOH_BYTES => {
                        println!("{} {} :: could not deserialize, will execute command without substitution", color::timestamp(), color::key_expr(sample.key_expr()));

                        Command::new("/usr/bin/env")
                            .arg("bash")
                            .arg("-c")
                            .arg(&command)
                            .stdout(Stdio::inherit())
                            .stderr(Stdio::inherit())
                            .status()
                            .await?;
                    }

                    other => {
                        println!("received message with unsupported encoding {other}")
                    }
                }
            }
        }
    }

    Ok(())
}
