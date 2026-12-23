#[cfg(target_os = "android")]
mod android;

use color_eyre::Result;
use orb_relay_client::Auth;
use zenorb::Zenorb;

pub(crate) async fn resolve(token: Option<&str>, session: &Zenorb) -> Result<Auth> {
    if let Some(token) = token {
        return Ok(Auth::Token(token.into()));
    }

    platform_auth(session).await
}

#[cfg(target_os = "android")]
async fn platform_auth(session: &Zenorb) -> Result<Auth> {
    Ok(Auth::TokenReceiver(android::watch_token(session).await?))
}

#[cfg(target_os = "linux")]
async fn platform_auth(_session: &Zenorb) -> Result<Auth> {
    use color_eyre::eyre::{eyre, Context};
    use orb_info::TokenTaskHandle;
    use std::time::Duration;
    use tokio::time;
    use tokio_util::sync::CancellationToken;
    use tracing::warn;
    use zbus::Connection;

    let shutdown_token = CancellationToken::new();
    let get_token = async || {
        let connection = Connection::session()
            .await
            .map_err(|e| eyre!("failed to establish zbus conn: {e}"))?;

        TokenTaskHandle::spawn(&connection, &shutdown_token)
            .await
            .wrap_err("failed to get auth token!")
    };

    let token_rec_fut = async {
        loop {
            match get_token().await {
                Err(e) => {
                    warn!("{e}! trying again in 5s");
                    time::sleep(Duration::from_secs(5)).await;
                    continue;
                }

                Ok(t) => break t.token_recv,
            }
        }
    };

    let token_rec = time::timeout(Duration::from_secs(60), token_rec_fut)
        .await
        .wrap_err("could not get auth token after 60s")?;

    Ok(Auth::TokenReceiver(token_rec))
}
