use color_eyre::eyre::{ensure, eyre, Context, Result};
use std::time::Duration;
use tokio::{sync::watch, time};
use tracing::warn;
use zenorb::Zenorb;

pub(super) async fn watch_token(session: &Zenorb) -> Result<watch::Receiver<String>> {
    let (tx, mut rx) = watch::channel(String::new());
    let session = session.clone();

    tokio::spawn(async move {
        loop {
            let delay = match query_token(&session).await {
                Ok(token) => {
                    if tx.send(token).is_err() {
                        return;
                    }

                    // DICE can rotate a 60-second token halfway through its lifetime.
                    Duration::from_secs(15)
                }
                Err(error) => {
                    warn!(%error, "Cannot get token from protest, retrying in 5s");
                    Duration::from_secs(5)
                }
            };

            tokio::select! {
                _ = tx.closed() => return,
                _ = time::sleep(delay) => {}
            }
        }
    });

    time::timeout(Duration::from_secs(60), rx.changed())
        .await
        .wrap_err("no token from protest after 60s")?
        .wrap_err("protest token watcher stopped")?;

    Ok(rx)
}

async fn query_token(session: &Zenorb) -> Result<String> {
    let replies = session
        .get("protest/token")
        .timeout(Duration::from_secs(5))
        .await
        .map_err(|e| eyre!("failed to query protest: {e}"))?;

    let reply = replies
        .recv_async()
        .await
        .map_err(|e| eyre!("no reply from protest: {e}"))?
        .into_result()
        .map_err(|_| eyre!("protest could not provide a token"))?;

    let value = reply
        .payload()
        .try_to_string()
        .map_err(|_| eyre!("protest token is not UTF-8"))?;
    let token = value.trim_end_matches(['\r', '\n']);
    ensure!(!token.trim().is_empty(), "protest token is empty");

    Ok(token.to_owned())
}
