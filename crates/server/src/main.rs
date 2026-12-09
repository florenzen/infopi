// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::error::Error;
use std::io::IsTerminal;
use std::io::Read;
use std::net::SocketAddr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum_server::tls_rustls::RustlsConfig;
use clap::{Parser, Subcommand};
use infokiosk_server::admin_api::AdminState;
use infokiosk_server::admin_config::ConfigAccess;
use infokiosk_server::auth::SystemClock;
use infokiosk_server::config::{ConfigStore, load_secrets};
use infokiosk_server::frontend::Embedded;
use infokiosk_server::http::HttpClient;
use infokiosk_server::runtime::{Options, Runtime};
use infokiosk_server::tls::{self, TlsFiles};
use infokiosk_server::token::DisplayToken;
use infokiosk_server::users::{UserStore, random_password};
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
    /// manage the admin users; works while the server is running
    User(UserArgs),
}

#[derive(Debug, clap::Args)]
struct UserArgs {
    #[arg(long, env = "INFOKIOSK_DATA_DIR", default_value = "/var/lib/infokiosk")]
    data_dir: PathBuf,
    #[command(subcommand)]
    command: UserCommand,
}

#[derive(Debug, Subcommand)]
enum UserCommand {
    /// add a user; without --password-stdin, a random password is printed and must be changed at first login
    Add {
        name: String,
        /// read the password from standard input instead
        #[arg(long)]
        password_stdin: bool,
        /// the password has to be changed at first login
        #[arg(long)]
        must_change: bool,
    },
    /// set a random password, print it and end the user's sessions; it must be changed at next login
    Reset { name: String },
    /// list the users
    List,
    /// remove a user; the last one cannot be removed
    Remove { name: String },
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
    /// the local CA's certificate, offered for download as /ca.crt
    #[arg(long, env = "INFOKIOSK_CA_CERT")]
    ca_cert: Option<PathBuf>,
    /// another origin that may send changing requests to the admin API, like trunk's dev server
    #[arg(
        long = "allowed-origin",
        env = "INFOKIOSK_ALLOWED_ORIGINS",
        value_delimiter = ','
    )]
    allowed_origins: Vec<String>,
    /// development mode: without --tls-cert, a self-signed certificate is created in the data directory
    #[arg(long)]
    dev: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        // no color codes in the journal
        .with_ansi(std::io::stdout().is_terminal())
        .init();
    let result = match Cli::parse().command {
        Command::Serve(args) => serve(args).await,
        Command::User(args) => manage_users(args),
    };
    // the message, not the Debug form that returning the error from main would print
    if let Err(error) = result {
        eprintln!("error: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn serve(args: ServeArgs) -> Result<(), Box<dyn Error>> {
    info!(
        version = infokiosk_protocol::VERSION,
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
    let (secrets_tx, secrets) = watch::channel(Arc::new(load_secrets(&args.data_dir)?));
    let token = Arc::new(DisplayToken::load_or_create(&args.data_dir)?);
    let client = Arc::new(HttpClient::new(PER_HOST_INTERVAL));
    let runtime = Runtime::start(
        store.subscribe(),
        secrets,
        client.clone(),
        Options::new(args.data_dir.join("cache")),
    )?;

    let mut sockets = ListenFd::from_env();
    let names = std::env::var("LISTEN_FDNAMES").ok();
    let mut take = |name, unnamed| match socket_index(names.as_deref(), name, unnamed) {
        Some(index) => sockets.take_tcp_listener(index),
        None => Ok(None),
    };
    let display_listener = listener(take("display", 0)?, args.display_addr)?;
    let admin_listener = listener(take("admin", 1)?, args.admin_addr)?;
    info!(addr = %display_listener.local_addr()?, "display API listening");
    info!(addr = %admin_listener.local_addr()?, "admin app listening (HTTPS)");

    let display_router = display_api::router(runtime.feed(), token);
    let config = Arc::new(ConfigAccess::new(&args.data_dir, store, secrets_tx));
    let admin_state = AdminState::open(
        &args.data_dir,
        Arc::new(SystemClock),
        config,
        client.clone(),
    )?;
    let admin_router = admin_app::router(
        admin_state,
        Arc::new(Embedded),
        admin_app::Options {
            allowed_origins: args.allowed_origins,
            ca_cert: args.ca_cert,
        },
    );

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
        .serve(admin_router.into_make_service_with_connect_info::<SocketAddr>());
    tokio::try_join!(display, admin)?;
    info!("stopped");
    Ok(())
}

/// Which passed socket is which. The two ports come from two socket units, because the admin
/// one is bound to a network interface, and systemd doesn't promise their order. The units
/// name them with `FileDescriptorName=`; without names, like from `systemfd` in dev, the
/// display API comes first.
fn socket_index(names: Option<&str>, name: &str, unnamed: usize) -> Option<usize> {
    match names {
        Some(names) => names.split(':').position(|n| n == name),
        None => Some(unnamed),
    }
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

/// prints to stdout, not the log: a generated password is meant to be seen once
fn manage_users(args: UserArgs) -> Result<(), Box<dyn Error>> {
    let users = UserStore::new(&args.data_dir);
    if !matches!(args.command, UserCommand::List) {
        check_owner(&args.data_dir)?;
    }
    match args.command {
        UserCommand::Add {
            name,
            password_stdin,
            must_change,
        } => {
            if password_stdin {
                let mut password = String::new();
                std::io::stdin().read_to_string(&mut password)?;
                let password = password.strip_suffix('\n').unwrap_or(&password);
                let password = password.strip_suffix('\r').unwrap_or(password);
                users.add(&name, password, must_change)?;
                println!("added {name}");
            } else {
                let password = random_password();
                users.add(&name, &password, true)?;
                println!("added {name}, password: {password}");
                println!("it has to be changed at the first login");
            }
        }
        UserCommand::Reset { name } => {
            let password = random_password();
            users.set_password(&name, &password, true)?;
            println!("new password for {name}: {password}");
            println!("it has to be changed at the next login");
        }
        UserCommand::List => {
            for user in users.load()?.users {
                let note = if user.must_change {
                    "  (must change password)"
                } else {
                    ""
                };
                println!("{}{note}", user.name);
            }
        }
        UserCommand::Remove { name } => {
            users.remove(&name)?;
            println!("removed {name}");
        }
    }
    Ok(())
}

/// files written by another user (like root) would end up unreadable for the server
fn check_owner(data_dir: &Path) -> Result<(), Box<dyn Error>> {
    let owner = std::fs::metadata(data_dir)
        .map_err(|e| format!("{}: {e}", data_dir.display()))?
        .uid();
    // owned by the process's effective user
    let me = std::fs::metadata("/proc/self")?.uid();
    if owner != me {
        return Err(format!(
            "{} belongs to another user; run this as that user, like `sudo -u infokiosk infokiosk-server user …`",
            data_dir.display()
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::socket_index;

    #[test]
    fn sockets_by_their_systemd_names() {
        assert_eq!(socket_index(Some("admin:display"), "display", 0), Some(1));
        assert_eq!(socket_index(Some("admin:display"), "admin", 1), Some(0));
        assert_eq!(socket_index(Some("admin"), "display", 0), None);
        assert_eq!(socket_index(None, "admin", 1), Some(1));
    }
}
