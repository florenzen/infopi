use std::error::Error;
use std::path::PathBuf;

use clap::Parser;
use infokiosk_display::connection::{self, Options};
use infokiosk_display::state::ClientState;
use infokiosk_display::ui::{MainWindow, Ui};
use slint::ComponentHandle;
use tokio::sync::mpsc;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// base URL of the server's display API
    #[arg(long, env = "INFOKIOSK_SERVER", default_value = "http://127.0.0.1:81")]
    server: String,
    /// bearer token for the display API, written by the server
    #[arg(
        long,
        env = "INFOKIOSK_TOKEN_FILE",
        default_value = "/var/lib/infokiosk/display-token"
    )]
    token_file: PathBuf,
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args = Args::parse();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        api_version = infokiosk_protocol::API_VERSION,
        server = args.server,
        "starting"
    );

    let mut ui = Ui::new(MainWindow::new()?);
    let window = ui.window().clone_strong();
    window.window().set_fullscreen(true);

    let (updates, mut received) = mpsc::unbounded_channel();
    let options = Options::new(args.server, args.token_file);
    // Slint owns the main thread, the connection gets its own runtime
    std::thread::Builder::new()
        .name("connection".into())
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("the Tokio runtime starts")
                .block_on(connection::run(options, updates));
        })?;

    slint::spawn_local(async move {
        let mut state = ClientState::default();
        while let Some(update) = received.recv().await {
            state.apply(update);
            // one redraw for a burst of events
            while let Ok(update) = received.try_recv() {
                state.apply(update);
            }
            ui.show(&state);
        }
    })?;
    window.run()?;
    Ok(())
}
