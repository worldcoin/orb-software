use crate::args::Args;
#[cfg(target_os = "linux")]
use color_eyre::eyre::Context;
use color_eyre::{eyre::ContextCompat, Result};
use orb_endpoints::{v1::Endpoints, Backend};
#[cfg(target_os = "linux")]
use orb_info::orb_os_release::{OrbOsPlatform, OrbOsRelease};
use orb_info::OrbId;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Debug, Clone)]
pub struct Settings {
    pub orb_id: OrbId,
    #[cfg(target_os = "linux")]
    pub orb_platform: OrbOsPlatform,
    pub relay_host: String,
    pub relay_namespace: String,
    pub target_service_id: String,
    #[cfg(target_os = "linux")]
    /// Filesystem path used to persist data
    pub store_path: PathBuf,
    #[cfg(target_os = "linux")]
    /// Path to the calibration file (configurable for testing)
    pub calibration_file_path: PathBuf,
    #[cfg(target_os = "linux")]
    /// Path to the OS release file (configurable for testing)
    pub os_release_path: PathBuf,
    #[cfg(target_os = "linux")]
    /// Path to the versions file (configurable for testing)
    pub versions_file_path: PathBuf,
    #[cfg(target_os = "linux")]
    /// Path to the RGB focus calibration file (configurable for testing)
    pub rgb_focus_calibration_file_path: PathBuf,
    #[cfg(target_os = "linux")]
    /// Path to the downloads directory (configurable for testing)
    pub downloads_path: PathBuf,
    #[cfg(target_os = "linux")]
    /// Path to the orb name file (configurable for testing)
    pub orb_name_path: PathBuf,
    pub zenoh_port: u16,
}

impl Settings {
    pub async fn from_args(
        args: &Args,
        #[cfg(target_os = "linux")] store_path: impl AsRef<Path>,
    ) -> Result<Self> {
        let orb_id = if let Some(id) = &args.orb_id {
            OrbId::from_str(id)?
        } else {
            OrbId::read().await?
        };

        #[cfg(target_os = "linux")]
        let orb_platform = if let Some(platform) = &args.orb_platform {
            match platform.as_str() {
                "diamond" => OrbOsPlatform::Diamond,
                "pearl" => OrbOsPlatform::Pearl,
                _ => unreachable!("handled in argument parsing"),
            }
        } else {
            let os_release = OrbOsRelease::read().await.context(
                "failed to read os-release. Please provide --orb-platform argument",
            )?;
            os_release.orb_os_platform_type
        };

        let relay_host = args
            .relay_host
            .clone()
            .or_else(|| {
                Backend::from_env()
                    .ok()
                    .map(|backend| Endpoints::new(backend, &orb_id).relay.to_string())
            })
            .wrap_err("could not get Backend Endpoint from env")?;

        let relay_namespace = args
            .relay_namespace
            .clone()
            .wrap_err("relay namespace MUST be provided")?;

        let target_service_id = args
            .target_service_id
            .clone()
            .wrap_err("target service id MUST be provided")?;

        #[cfg(target_os = "linux")]
        let downloads_path = match orb_platform {
            OrbOsPlatform::Diamond => PathBuf::from("/mnt/scratch"),
            OrbOsPlatform::Pearl => PathBuf::from("/mnt/updates"),
        };

        Ok(Self {
            orb_id,
            #[cfg(target_os = "linux")]
            orb_platform,
            relay_host,
            relay_namespace,
            target_service_id,
            #[cfg(target_os = "linux")]
            store_path: store_path.as_ref().to_path_buf(),
            #[cfg(target_os = "linux")]
            calibration_file_path: PathBuf::from("/usr/persistent/calibration.json"),
            #[cfg(target_os = "linux")]
            os_release_path: PathBuf::from("/etc/os-release"),
            #[cfg(target_os = "linux")]
            versions_file_path: PathBuf::from("/usr/persistent/versions.json"),
            #[cfg(target_os = "linux")]
            rgb_focus_calibration_file_path: PathBuf::from(
                "/usr/persistent/rgb_focus_calibration.json",
            ),
            #[cfg(target_os = "linux")]
            downloads_path,
            #[cfg(target_os = "linux")]
            orb_name_path: PathBuf::from("/usr/persistent/orb-name"),
            zenoh_port: 7447,
        })
    }
}
