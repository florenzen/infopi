#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, TestingBackend, TestingBackendOptions};
use infokiosk_display::backlight::Backlight;
use infokiosk_display::state::{ClientState, Update};
use infokiosk_display::ui::{MainWindow, Ui};
use infokiosk_protocol::{
    Detail, DisplayEvent, DisplaySettings, InstanceId, Language, Layout, Page, PageId, PaneStatus,
    PaneView, Snapshot, TextLine,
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
