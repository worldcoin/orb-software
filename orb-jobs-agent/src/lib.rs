pub mod args;
#[cfg(target_os = "linux")]
pub mod handlers;
pub mod job_system;
pub mod program;
#[cfg(target_os = "linux")]
pub mod reboot;
pub mod settings;
#[cfg(target_os = "linux")]
pub mod shell;
pub mod statsd;

mod conn_change;

use orb_build_info::{make_build_info, BuildInfo};

pub const BUILD_INFO: BuildInfo = make_build_info!();
