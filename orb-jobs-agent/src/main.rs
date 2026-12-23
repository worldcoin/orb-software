mod auth;

use clap::Parser;
use color_eyre::eyre::Result;
use orb_jobs_agent::args::Args;
use orb_jobs_agent::program::{self, Deps};
use orb_jobs_agent::settings::Settings;
#[cfg(target_os = "linux")]
use orb_jobs_agent::shell::Host;
use orb_jobs_agent::statsd::dd::DogstatsdClient;
use std::sync::Arc;
use tracing::info;
use zenorb::Zenorb;

#[tokio::main]
async fn main() -> Result<()> {
    color_eyre::install()?;

    let telemetry = orb_telemetry::TelemetryConfig::new();

    #[cfg(target_os = "linux")]
    let telemetry = telemetry.with_journald("worldcoin-jobs-agent");

    #[cfg(target_os = "android")]
    let telemetry = telemetry.with_logcat(c"orb-jobs-agent");

    let tel_flusher = telemetry.init();

    let args = Args::parse();
    let result = run(&args).await;
    tel_flusher.flush().await;
    result
}

async fn run(args: &Args) -> Result<()> {
    info!("Starting jobs agent");

    let settings = Settings::from_args(
        args,
        #[cfg(target_os = "linux")]
        "/mnt/scratch",
    )
    .await?;

    info!("conecting to zenoh");
    let zenorb = Zenorb::from_cfg(zenorb::default_cfg())
        .orb_id(settings.orb_id.clone())
        .with_name("jobs-agent")
        .await?;

    let auth = auth::resolve(args.orb_token.as_deref(), &zenorb).await?;

    #[cfg(target_os = "linux")]
    let connection = zbus::Connection::session().await?;

    let deps = Deps {
        auth,
        #[cfg(target_os = "linux")]
        shell: Arc::new(Host),
        zenorb,
        #[cfg(target_os = "linux")]
        session_dbus: connection,
        settings,
        statsd: Arc::new(DogstatsdClient::new()),
    };

    program::run(deps).await?;

    info!("Shutting down jobs agent completed");
    Ok(())
}
