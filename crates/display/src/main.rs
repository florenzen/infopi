// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::error::Error;
use std::io::IsTerminal;
use std::path::PathBuf;

use clap::Parser;
use infokiosk_display::backlight::{self, Backlight, NoBacklight, SysfsBacklight};
use infokiosk_display::connection::{self, Options};
use infokiosk_display::state::{ClientState, Update};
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
    /// sysfs backlight device to switch off while the screen is blank, or `auto` for the
    /// first one in /sys/class/backlight; without it blanking only draws black
    #[arg(long, env = "INFOKIOSK_BACKLIGHT")]
    backlight: Option<String>,
    /// let the shutdown button really power off the system; without it, it only logs
    #[arg(long, env = "INFOKIOSK_POWER_OFF")]
    power_off: bool,
}

fn open_backlight(choice: Option<&str>) -> Result<Box<dyn Backlight>, Box<dyn Error>> {
    let device = match choice {
        None => None,
        Some("auto") => {
            let found = SysfsBacklight::find(backlight::SYSFS_CLASS.as_ref())?;
            if found.is_none() {
                tracing::warn!("no backlight device in {}", backlight::SYSFS_CLASS);
            }
            found
        }
        Some(path) => Some(SysfsBacklight::open(path)?),
    };
    Ok(match device {
        Some(device) => {
            tracing::info!(device = %device.dir().display(), "backlight");
            Box::new(device)
        }
        None => Box::new(NoBacklight),
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        // no color codes in the journal
        .with_ansi(std::io::stdout().is_terminal())
        .init();
    let args = Args::parse();
    tracing::info!(
        version = infokiosk_protocol::VERSION,
        api_version = infokiosk_protocol::API_VERSION,
        server = args.server,
        "starting"
    );

    let ui = Ui::new(
        MainWindow::new()?,
        open_backlight(args.backlight.as_deref())?,
    );
    let window = ui.window().clone_strong();
    window.window().set_fullscreen(true);

    let (updates, mut received) = mpsc::unbounded_channel();
    let (refreshes, refresh_requests) = mpsc::unbounded_channel();
    let (calendar_requests, calendar_receiver) = mpsc::unbounded_channel();
    ui.set_calendar_requests(calendar_requests);
    let (departure_requests, departure_receiver) = mpsc::unbounded_channel();
    ui.set_departure_requests(departure_requests);
    window.on_refresh_pane(move |id| {
        let _ = refreshes.send(id.to_string());
    });
    let weak = window.as_weak();
    let power_off = args.power_off;
    window.on_power_off(move || {
        tracing::info!("powering off");
        if let Err(error) = infokiosk_display::power::power_off(power_off) {
            tracing::error!("cannot power off: {error}");
            if let Some(window) = weak.upgrade() {
                window.set_shutting_down(false);
            }
        }
    });
    let options = Options::new(args.server, args.token_file);
    // Slint owns the main thread, the connection gets its own runtime
    std::thread::Builder::new()
        .name("connection".into())
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("the Tokio runtime starts")
                .block_on(async {
                    tokio::join!(
                        connection::run(options.clone(), updates.clone()),
                        connection::send_refreshes(options.clone(), refresh_requests),
                        connection::fetch_calendars(
                            options.clone(),
                            calendar_receiver,
                            updates.clone()
                        ),
                        connection::fetch_departures(options, departure_receiver, updates),
                    )
                });
        })?;

    slint::spawn_local(async move {
        let mut state = ClientState::default();
        let apply = |state: &mut ClientState, update: Update| match update {
            Update::CalendarRange(request, calendar) => {
                ui.add_calendar_range(&request, calendar.as_deref());
            }
            Update::Departures(request, departures) => {
                ui.add_departures(&request, departures.as_deref());
            }
            update => state.apply(update),
        };
        while let Some(update) = received.recv().await {
            apply(&mut state, update);
            // one redraw for a burst of events
            while let Ok(update) = received.try_recv() {
                apply(&mut state, update);
            }
            ui.show(&state);
        }
    })?;
    window.run()?;
    Ok(())
}
