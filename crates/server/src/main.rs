use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum_server::tls_rustls::RustlsConfig;
use clap::{Parser, Subcommand};
use infokiosk_server::config::{ConfigStore, load_secrets};
use infokiosk_server::frontend::Embedded;
use infokiosk_server::http::HttpClient;
use infokiosk_server::runtime::{Options, Runtime};
use infokiosk_server::tls::{self, TlsFiles};
use infokiosk_server::token::DisplayToken;
use infokiosk_server::{admin_app, display_api};
use listenfd::ListenFd;
use tokio::sync::watch;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

/// one request per second and host, across all pane instances
const PER_HOST_INTERVAL: Duration = Duration::from_secs(1);
/// open admin requests get this long to finish on shutdown
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);

#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// run the server
    Serve(ServeArgs),
}

#[derive(Debug, clap::Args)]
struct ServeArgs {
    #[arg(long, env = "INFOKIOSK_DATA_DIR", default_value = "/var/lib/infokiosk")]
    data_dir: PathBuf,
    /// only used without systemd socket activation; port 81 needs privileges the server does not have
    #[arg(long, env = "INFOKIOSK_DISPLAY_ADDR", default_value = "127.0.0.1:8081")]
    display_addr: SocketAddr,
    /// only used without systemd socket activation, which binds the admin interface on the Pi
    #[arg(long, env = "INFOKIOSK_ADMIN_ADDR", default_value = "0.0.0.0:8443")]
    admin_addr: SocketAddr,
    #[arg(long, env = "INFOKIOSK_TLS_CERT", requires = "tls_key")]
    tls_cert: Option<PathBuf>,
    #[arg(long, env = "INFOKIOSK_TLS_KEY", requires = "tls_cert")]
    tls_key: Option<PathBuf>,
    /// development mode: without --tls-cert, a self-signed certificate is created in the data directory
    #[arg(long)]
    dev: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    match Cli::parse().command {
        Command::Serve(args) => serve(args).await,
    }
}

async fn serve(args: ServeArgs) -> Result<(), Box<dyn Error>> {
    info!(
        version = env!("CARGO_PKG_VERSION"),
        api_version = infokiosk_protocol::API_VERSION,
        data_dir = %args.data_dir.display(),
        "starting"
    );

    let tls = match (args.tls_cert, args.tls_key) {
        (Some(cert), Some(key)) => TlsFiles { cert, key },
        _ if args.dev => {
            warn!("no TLS certificate configured, using a self-signed one for development");
            tls::dev_certificate(&args.data_dir)?
        }
        _ => return Err("--tls-cert and --tls-key are required, except with --dev".into()),
    };
    let tls = RustlsConfig::from_pem_file(&tls.cert, &tls.key).await?;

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
    let mut sockets = ListenFd::from_env();
    let display_listener = listener(sockets.take_tcp_listener(0)?, args.display_addr)?;
    let admin_listener = listener(sockets.take_tcp_listener(1)?, args.admin_addr)?;
    info!(addr = %display_listener.local_addr()?, "display API listening");
    info!(addr = %admin_listener.local_addr()?, "admin app listening (HTTPS)");

    let display_router = display_api::router(runtime.feed(), token);
    let admin_router = admin_app::router(Arc::new(Embedded));

    let handle = axum_server::Handle::new();
    let (stop, stopped) = watch::channel(false);
    tokio::spawn({
        let handle = handle.clone();
        async move {
            shutdown().await;
            info!("stopping");
            // ends the event streams, which graceful shutdown waits for
            drop(runtime);
            handle.graceful_shutdown(Some(SHUTDOWN_GRACE));
            stop.send_replace(true);
        }
    });

    let display = axum::serve(
        tokio::net::TcpListener::from_std(display_listener)?,
        display_router,
    )
    .with_graceful_shutdown(async move {
        let mut stopped = stopped;
        let _ = stopped.wait_for(|&stopped| stopped).await;
    });
    let admin = axum_server::from_tcp_rustls(admin_listener, tls)?
        .handle(handle)
        .serve(admin_router.into_make_service());
    tokio::try_join!(display, admin)?;
    info!("stopped");
    Ok(())
}

fn listener(
    passed: Option<std::net::TcpListener>,
    addr: SocketAddr,
) -> std::io::Result<std::net::TcpListener> {
    let listener = match passed {
        Some(listener) => listener,
        None => std::net::TcpListener::bind(addr)?,
    };
    listener.set_nonblocking(true)?;
    Ok(listener)
}

async fn shutdown() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("signal handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}
