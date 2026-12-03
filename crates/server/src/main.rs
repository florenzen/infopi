use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use infokiosk_server::config::{ConfigStore, load_secrets};
use infokiosk_server::display_api;
use infokiosk_server::http::HttpClient;
use infokiosk_server::runtime::{Options, Runtime};
use infokiosk_server::token::DisplayToken;
use listenfd::ListenFd;
use tokio::sync::watch;
use tracing::info;
use tracing_subscriber::EnvFilter;

/// one request per second and host, across all pane instances
const PER_HOST_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    #[arg(long, env = "INFOKIOSK_DATA_DIR", default_value = "/var/lib/infokiosk")]
    data_dir: PathBuf,
    /// only used without systemd socket activation; port 81 needs privileges the server does not have
    #[arg(long, env = "INFOKIOSK_DISPLAY_ADDR", default_value = "127.0.0.1:8081")]
    display_addr: SocketAddr,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args = Args::parse();
    info!(
        version = env!("CARGO_PKG_VERSION"),
        api_version = infokiosk_protocol::API_VERSION,
        data_dir = %args.data_dir.display(),
        "starting"
    );

    let store = ConfigStore::open(&args.data_dir)?;
    // the admin API sends secret changes through this channel
    let (_secrets_tx, secrets) = watch::channel(Arc::new(load_secrets(&args.data_dir)?));
    let token = Arc::new(DisplayToken::load_or_create(&args.data_dir)?);
    let client = Arc::new(HttpClient::new(PER_HOST_INTERVAL));
    let runtime = Runtime::start(
        store.subscribe(),
        secrets,
        client,
        Options::new(args.data_dir.join("cache")),
    )?;

    // socket 0 of infokiosk.socket is the display API, socket 1 the admin web app
    let listener = match ListenFd::from_env().take_tcp_listener(0)? {
        Some(listener) => listener,
        None => std::net::TcpListener::bind(args.display_addr)?,
    };
    listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(listener)?;
    info!(addr = %listener.local_addr()?, "display API listening");

    let router = display_api::router(runtime.feed(), token);
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown().await;
            info!("stopping");
            // ends the event streams, which graceful shutdown waits for
            drop(runtime);
        })
        .await?;
    info!("stopped");
    Ok(())
}

async fn shutdown() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("signal handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}
