// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, TestingBackend, TestingBackendOptions};
use infokiosk_display::backlight::Backlight;
use infokiosk_display::state::{ClientState, Update};
use infokiosk_display::ui::{MainWindow, Ui};
use infokiosk_protocol::{
    Calendar, CalendarColor, CalendarEvent, CalendarInfo, CalendarLabels, Departure, Departures,
    Detail, DisplayEvent, DisplaySettings, InstanceId, Language, Layout, Page, PageId, PaneStatus,
    PaneView, Product, Snapshot, StopLine, TextLine, WarningSeverity, Weather, WeatherDay,
    WeatherHour, WeatherIcon, WeatherNow, WeatherWarning,
};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

pub const WIDTH: f32 = 1280.;
pub const HEIGHT: f32 = 720.;

/// A UI on the testing backend with the software renderer, so text has real metrics
/// and screenshots work, and with mock time, so animations run only on request.
/// Each test thread gets its own backend.
pub struct Kiosk {
    pub ui: Ui,
    pub state: ClientState,
    pub backlight: Switches,
}

/// records each backlight switch, `true` for on
#[derive(Debug, Clone, Default)]
pub struct Switches(Rc<RefCell<Vec<bool>>>);

impl Switches {
    pub fn take(&self) -> Vec<bool> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

impl Backlight for Switches {
    fn set_on(&mut self, on: bool) -> std::io::Result<()> {
        self.0.borrow_mut().push(on);
        Ok(())
    }
}

impl Kiosk {
    pub fn new() -> Self {
        slint::platform::set_platform(Box::new(TestingBackend::new(TestingBackendOptions {
            mock_time: true,
            threading: false,
            renderer_name: Some("software".into()),
        })))
        .expect("one backend per test thread");
        let backlight = Switches::default();
        let ui = Ui::new(MainWindow::new().unwrap(), Box::new(backlight.clone()));
        // so screenshots survive version bumps
        ui.window().set_version("0.0.0".into());
        ui.window()
            .window()
            .set_size(slint::LogicalSize::new(WIDTH, HEIGHT));
        ui.window().show().unwrap();
        let kiosk = Self {
            ui,
            state: ClientState::default(),
            backlight,
        };
        kiosk.ui.show(&kiosk.state);
        kiosk
    }

    pub fn with_snapshot(snapshot: Snapshot) -> Self {
        let mut kiosk = Self::new();
        kiosk.event(DisplayEvent::LayoutChanged(snapshot));
        kiosk
    }

    pub fn window(&self) -> &MainWindow {
        self.ui.window()
    }

    pub fn apply(&mut self, update: Update) {
        self.state.apply(update);
        self.ui.show(&self.state);
        wait(Duration::from_millis(1));
    }

    pub fn event(&mut self, event: DisplayEvent) {
        self.apply(Update::Event(event));
    }

    /// the element labeled `label`; panics unless there is exactly one on screen
    pub fn find(&self, label: &str) -> ElementHandle {
        let mut found = self.labeled(label);
        assert_eq!(found.len(), 1, "elements labeled {label:?}");
        found.remove(0)
    }

    pub fn labeled_y(&self, label: &str) -> Option<f32> {
        self.labeled(label).first().map(|e| e.absolute_position().y)
    }

    pub fn has(&self, label: &str) -> bool {
        !self.labeled(label).is_empty()
    }

    /// A `Text` takes its text as label, so a labeled row or tab around it matches too;
    /// only the outermost match counts.
    fn labeled(&self, label: &str) -> Vec<ElementHandle> {
        let found: Vec<_> = ElementHandle::find_by_accessible_label(self.window(), label)
            .filter(on_screen)
            .collect();
        found
            .iter()
            .filter(|e| {
                !found
                    .iter()
                    .any(|other| contains(other, e) && !contains(e, other))
            })
            .cloned()
            .collect()
    }

    pub fn count(&self, id: &str) -> usize {
        ElementHandle::find_by_element_id(self.window(), id).count()
    }

    /// ends with an exit event like a touch screen; the idle timer relies on it
    pub fn tap(&self, (x, y): (f32, f32)) {
        self.pointer(WindowEvent::PointerPressed {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        });
        wait(Duration::from_millis(50));
        self.pointer(WindowEvent::PointerReleased {
            position: LogicalPosition::new(x, y),
            button: PointerEventButton::Left,
        });
        self.pointer(WindowEvent::PointerExited);
        settle();
    }

    pub fn tap_on(&self, label: &str) {
        self.tap(center(&self.find(label)));
    }

    /// a finger drag in small steps, about 60 moves per second
    pub fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        let steps = 20;
        self.pointer(WindowEvent::PointerPressed {
            position: LogicalPosition::new(from.0, from.1),
            button: PointerEventButton::Left,
        });
        for step in 1..=steps {
            wait(Duration::from_millis(16));
            let t = step as f32 / steps as f32;
            self.pointer(WindowEvent::PointerMoved {
                position: LogicalPosition::new(
                    from.0 + (to.0 - from.0) * t,
                    from.1 + (to.1 - from.1) * t,
                ),
            });
        }
        self.pointer(WindowEvent::PointerReleased {
            position: LogicalPosition::new(to.0, to.1),
            button: PointerEventButton::Left,
        });
        self.pointer(WindowEvent::PointerExited);
        settle();
    }

    pub fn swipe_left(&self) {
        self.drag((900., 400.), (300., 400.));
    }

    pub fn swipe_right(&self) {
        self.drag((300., 400.), (900., 400.));
    }

    fn pointer(&self, event: WindowEvent) {
        self.window().window().dispatch_event(event);
    }
}

pub fn wait(duration: Duration) {
    i_slint_backend_testing::mock_elapsed_time(duration);
}

/// long enough for the snap animation and the Flickable to come to rest
pub fn settle() {
    for _ in 0..20 {
        wait(Duration::from_millis(100));
    }
}

/// elements of other pages exist too, just outside the window
pub fn on_screen(element: &ElementHandle) -> bool {
    let (x, y) = center(element);
    (0. ..WIDTH).contains(&x) && (0. ..HEIGHT).contains(&y)
}

fn contains(outer: &ElementHandle, inner: &ElementHandle) -> bool {
    let (o, os, i, is) = (
        outer.absolute_position(),
        outer.size(),
        inner.absolute_position(),
        inner.size(),
    );
    o.x <= i.x
        && o.y <= i.y
        && i.x + is.width <= o.x + os.width
        && i.y + is.height <= o.y + os.height
}

pub fn center(element: &ElementHandle) -> (f32, f32) {
    let position = element.absolute_position();
    let size = element.size();
    (position.x + size.width / 2., position.y + size.height / 2.)
}

pub fn line(text: &str) -> TextLine {
    TextLine {
        text: text.into(),
        detail: None,
    }
}

pub fn line_with_detail(text: &str, detail: &[&str]) -> TextLine {
    TextLine {
        text: text.into(),
        detail: Some(Detail {
            title: text.into(),
            lines: detail.iter().map(|&l| l.into()).collect(),
        }),
    }
}

pub fn pane(id: &str, title: &str, lines: Vec<TextLine>) -> PaneView {
    PaneView {
        instance_id: InstanceId(id.into()),
        title: title.into(),
        status: PaneStatus::default(),
        layout: Layout::Text { lines },
    }
}

pub fn page(id: &str, title: &str, panes: Vec<PaneView>) -> Page {
    Page {
        id: PageId(id.into()),
        title: title.into(),
        panes,
    }
}

/// Three pages as the demo panes produce them: the first one needs scrolling, the
/// second one has a stale pane and the third one a pane that never fetched.
pub fn snapshot() -> Snapshot {
    let news = PaneView {
        status: PaneStatus {
            updated_at_text: Some("Stand: 14:05".into()),
            stale: false,
            error_text: None,
            ..PaneStatus::default()
        },
        ..pane(
            "news",
            "Nachrichten",
            (1..=12)
                .map(|n| {
                    line_with_detail(
                        &format!("Meldung {n}"),
                        &[&format!("Zeile {n} von 12"), "Weitere Einzelheiten"],
                    )
                })
                .collect(),
        )
    };
    let transit = PaneView {
        status: PaneStatus {
            updated_at_text: Some("Stand: 13:58".into()),
            stale: true,
            error_text: Some("Datenquelle nicht erreichbar".into()),
            ..PaneStatus::default()
        },
        ..pane(
            "transit",
            "Abfahrten",
            vec![line("S1 Wannsee, 3 Min."), line("U2 Pankow, 7 Min.")],
        )
    };
    let school = PaneView {
        status: PaneStatus {
            updated_at_text: None,
            stale: false,
            error_text: Some("Datenquelle meldet Fehler 503".into()),
            ..PaneStatus::default()
        },
        ..pane("school", "Stundenplan", vec![])
    };
    Snapshot::new(
        DisplaySettings {
            language: Language::De,
            blank_timeout_seconds: 300,
        },
        vec![
            page(
                "home",
                "Heute",
                vec![
                    pane("clock", "Uhr", vec![line("14:05"), line("Mo., 2. März")]),
                    news,
                ],
            ),
            page("transit", "Verkehr", vec![transit]),
            page("school", "Schule", vec![school]),
        ],
    )
}

/// One calendar pane on a page of its own, on Saturday 5 December 2026, with the events
/// of November to February. `events` adds to the ones every test sees.
pub fn calendar_snapshot() -> Snapshot {
    let mut events = vec![
        timed(0, "Papiertonne", "2026-11-30T07:00", "2026-11-30T08:00"),
        timed(0, "Turnen", "2026-12-01T16:00", "2026-12-01T17:00"),
        timed(0, "Klavier", "2026-12-01T17:00", "2026-12-01T17:45"),
        timed(1, "Elternabend", "2026-12-01T19:30", "2026-12-01T21:00"),
        timed(0, "Chor", "2026-12-02T18:00", "2026-12-02T19:45"),
        timed(0, "Zahnarzt", "2026-12-03T10:00", "2026-12-03T11:00"),
        timed(0, "Telefonat", "2026-12-03T10:30", "2026-12-03T11:15"),
        timed(1, "Elternsprechtag", "2026-12-04T16:00", "2026-12-04T19:00"),
        all_day(1, "Klassenfahrt", "2026-12-03", "2026-12-06"),
        all_day(0, "Geburtstag Max", "2026-12-05", "2026-12-06"),
        timed(0, "Chor", "2026-12-09T18:00", "2026-12-09T19:45"),
        timed(0, "Nachtwanderung", "2026-12-11T22:00", "2026-12-12T02:00"),
        timed(0, "Chor", "2026-12-16T18:00", "2026-12-16T19:45"),
        all_day(1, "Weihnachtsferien", "2026-12-21", "2027-01-02"),
        timed(0, "Chor", "2027-01-13T18:00", "2027-01-13T19:45"),
    ];
    events.sort_by(|a, b| {
        a.start[..10]
            .cmp(&b.start[..10])
            .then(b.all_day.cmp(&a.all_day))
    });
    let calendar = Calendar {
        calendars: vec![
            CalendarInfo {
                name: "Familie".into(),
                color: CalendarColor::Blue,
            },
            CalendarInfo {
                name: "Schule".into(),
                color: CalendarColor::Orange,
            },
        ],
        from: "2026-11-01".into(),
        to: "2027-03-01".into(),
        today: "2026-12-05".into(),
        labels: CalendarLabels {
            weekdays: ["Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa.", "So."]
                .map(String::from)
                .into(),
            months: [
                "Januar",
                "Februar",
                "März",
                "April",
                "Mai",
                "Juni",
                "Juli",
                "August",
                "September",
                "Oktober",
                "November",
                "Dezember",
            ]
            .map(String::from)
            .into(),
        },
        events,
    };
    let pane = PaneView {
        instance_id: InstanceId("calendar".into()),
        title: "Kalender".into(),
        status: PaneStatus {
            updated_at_text: Some("Stand: 11:52".into()),
            refreshable: true,
            ..PaneStatus::default()
        },
        layout: Layout::Calendar(Box::new(calendar)),
    };
    Snapshot::new(
        DisplaySettings {
            language: Language::De,
            blank_timeout_seconds: 0,
        },
        vec![Page {
            id: PageId("calendar".into()),
            title: "Kalender".into(),
            panes: vec![pane],
        }],
    )
}

pub fn timed(calendar: u32, title: &str, start: &str, end: &str) -> CalendarEvent {
    event(calendar, title, false, start, end)
}

pub fn all_day(calendar: u32, title: &str, start: &str, end: &str) -> CalendarEvent {
    event(calendar, title, true, start, end)
}

fn event(calendar: u32, title: &str, all_day: bool, start: &str, end: &str) -> CalendarEvent {
    CalendarEvent {
        calendar,
        title: title.into(),
        all_day,
        start: start.into(),
        end: end.into(),
        detail: Detail {
            title: title.into(),
            lines: vec![
                format!("{start} – {end}"),
                format!("Kalender: {}", ["Familie", "Schule"][calendar as usize]),
            ],
        },
    }
}

/// a departure in the form the server sends, on time and without remarks
pub fn departure(time: &str, line: &str, product: Product, direction: &str) -> Departure {
    Departure {
        line: line.into(),
        product,
        direction: direction.into(),
        time: time.into(),
        delay: Some(0),
        cancelled: false,
        platform: String::new(),
        note: false,
        detail: Detail {
            title: format!("{line} → {direction}"),
            lines: vec![format!("Abfahrt {time}")],
        },
    }
}

/// the coming departures at a stop, on Sunday, 6 December 2026 at 16:18
pub fn departures_snapshot() -> Snapshot {
    let mut late = departure("16:21", "M5", Product::Tram, "S+U Hauptbahnhof");
    late.delay = Some(3);
    late.platform = "Pos. 1".into();
    late.note = true;
    late.detail.lines = vec![
        "Abfahrt 16:24 statt 16:21".into(),
        "Steig 1".into(),
        String::new(),
        "Bauarbeiten".into(),
        "Zwischen Hackescher Markt und Hauptbahnhof Ersatzverkehr mit Bussen.".into(),
    ];
    let mut cancelled = departure("16:35", "S7", Product::Suburban, "S Ahrensfelde Bhf");
    cancelled.cancelled = true;
    cancelled.delay = None;
    cancelled.platform = "3".into();
    cancelled.note = true;
    let mut subway = departure("16:20", "U2", Product::Subway, "U Pankow");
    subway.platform = "2".into();
    let departures = Departures {
        stop: "S+U Musterplatz".into(),
        from: "2026-12-06T16:18".into(),
        departures: vec![
            departure("16:19", "300", Product::Bus, "Tiergarten, Philharmonie"),
            subway,
            late,
            departure("16:28", "RE1", Product::Regional, "Frankfurt (Oder)"),
            cancelled,
            departure("16:40", "U2", Product::Subway, "U Ruhleben"),
            departure("16:41", "300", Product::Bus, "Tiergarten, Philharmonie"),
            departure("16:44", "F10", Product::Ferry, "Kladow"),
            departure("16:50", "ICE 1004", Product::Express, "München Hbf"),
        ],
        lines: [
            ("S7", Product::Suburban),
            ("U2", Product::Subway),
            ("M5", Product::Tram),
            ("100", Product::Bus),
            ("300", Product::Bus),
            ("M48", Product::Bus),
            ("N2", Product::Bus),
            ("RE1", Product::Regional),
            ("F10", Product::Ferry),
            ("ICE 1004", Product::Express),
        ]
        .into_iter()
        .map(|(name, product)| StopLine {
            name: name.into(),
            product,
        })
        .collect(),
    };
    let pane = PaneView {
        instance_id: InstanceId("stop".into()),
        title: "Abfahrten".into(),
        status: PaneStatus {
            updated_at_text: Some("Stand: 16:18".into()),
            refreshable: true,
            ..PaneStatus::default()
        },
        layout: Layout::Departures(Box::new(departures)),
    };
    Snapshot::new(
        DisplaySettings {
            language: Language::De,
            blank_timeout_seconds: 0,
        },
        vec![Page {
            id: PageId("transport".into()),
            title: "Abfahrten".into(),
            panes: vec![pane],
        }],
    )
}

/// Berlin on a Monday evening in December, as the server shows Open-Meteo's forecast
pub fn weather_snapshot() -> Snapshot {
    let hours = (0..24)
        .map(|i| {
            let hour = (21 + i) % 24;
            let rain = (2..=7).contains(&hour);
            WeatherHour {
                time: format!("{hour:02}:00"),
                icon: if rain {
                    WeatherIcon::Rain
                } else {
                    WeatherIcon::Overcast
                },
                temperature: format!("{}°", 1 + i / 6),
                precipitation: if rain { "0,6 mm".into() } else { String::new() },
                probability: format!("{} %", if rain { 90 } else { 10 }),
                wind: format!("{} km/h", 11 + i % 7),
                wind_direction: Some(250 + 2 * i as u16),
            }
        })
        .collect();
    let day = |label: &str, icon, condition: &str, max: &str, min: &str, rain: &str| WeatherDay {
        label: label.into(),
        today: label == "Heute",
        icon,
        condition: condition.into(),
        max: max.into(),
        min: min.into(),
        precipitation: rain.into(),
        probability: if rain.is_empty() { "10 %" } else { "100 %" }.into(),
        wind: "17 km/h".into(),
        wind_direction: Some(282),
        sunrise: "08:03".into(),
        sunset: "15:52".into(),
        detail: Detail {
            title: format!("{label}, Dezember"),
            lines: vec![
                condition.into(),
                format!("Höchstens {max}, mindestens {min}"),
                "Wind aus West bis 17 km/h, Böen bis 37 km/h".into(),
            ],
        },
    };
    let weather = Weather {
        place: "Alexanderplatz, Berlin".into(),
        warnings: vec![
            WeatherWarning {
                severity: WarningSeverity::Severe,
                title: "VORABINFORMATION UNWETTER vor GLATTEIS".into(),
                time: "morgen, 08:00 bis Mi., 9. Dezember, 00:00".into(),
                detail: Detail {
                    title: "VORABINFORMATION UNWETTER vor GLATTEIS".into(),
                    lines: vec![
                        "morgen, 08:00 bis Mi., 9. Dezember, 00:00".into(),
                        String::new(),
                        "Regen sorgt auf gefrorenen Böden gebietsweise für Glatteis.".into(),
                    ],
                },
            },
            WeatherWarning {
                severity: WarningSeverity::Minor,
                title: "Amtliche WARNUNG vor FROST".into(),
                time: "bis morgen, 10:00".into(),
                detail: Detail {
                    title: "Amtliche WARNUNG vor FROST".into(),
                    lines: vec!["bis morgen, 10:00".into()],
                },
            },
        ],
        now: WeatherNow {
            icon: WeatherIcon::Overcast,
            condition: "Bedeckt".into(),
            temperature: "2°".into(),
            feels_like: "gefühlt −2°".into(),
            wind: "12 km/h".into(),
            wind_direction: Some(254),
            gusts: "Böen 27 km/h".into(),
            humidity: "94 %".into(),
            pressure: "1034 hPa".into(),
            cloud_cover: "100 %".into(),
            precipitation: String::new(),
            sunrise: "08:02".into(),
            sunset: "15:52".into(),
        },
        hours,
        days: vec![
            day("Heute", WeatherIcon::Snow, "Schneegriesel", "2°", "−1°", ""),
            day(
                "Morgen",
                WeatherIcon::Rain,
                "Leichter Regen",
                "6°",
                "1°",
                "3,8 mm",
            ),
            day(
                "Mi. 9.",
                WeatherIcon::ShowersDay,
                "Leichte Regenschauer",
                "7°",
                "0°",
                "11,7 mm",
            ),
            day(
                "Do. 10.",
                WeatherIcon::Rain,
                "Leichter Regen",
                "8°",
                "5°",
                "6,3 mm",
            ),
            day(
                "Fr. 11.",
                WeatherIcon::SnowShowersDay,
                "Schneeschauer",
                "6°",
                "1°",
                "2,7 mm",
            ),
            day(
                "Sa. 12.",
                WeatherIcon::PartlyCloudyDay,
                "Teilweise bewölkt",
                "1°",
                "−2°",
                "",
            ),
            day("So. 13.", WeatherIcon::ClearDay, "Klar", "1°", "−2°", ""),
        ],
    };
    let pane = PaneView {
        instance_id: InstanceId("weather".into()),
        title: "Wetter".into(),
        status: PaneStatus {
            updated_at_text: Some("Stand: 21:45".into()),
            refreshable: true,
            ..PaneStatus::default()
        },
        layout: Layout::Weather(Box::new(weather)),
    };
    Snapshot::new(
        DisplaySettings {
            language: Language::De,
            blank_timeout_seconds: 0,
        },
        vec![Page {
            id: PageId("weather".into()),
            title: "Wetter".into(),
            panes: vec![pane],
        }],
    )
}
