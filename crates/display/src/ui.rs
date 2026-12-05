use std::cell::RefCell;
use std::rc::Rc;

use infokiosk_protocol::{
    API_VERSION, Detail, Language, Layout, Page, PaneView, TextLine, Timetable, TimetableLesson,
    TimetableWeek,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::backlight::Backlight;
use crate::state::{ClientState, Connection};

slint::include_modules!();

/// Keeps the window in step with the client state and switches the backlight with the
/// blank screen. Only rows that changed are replaced, so pages keep their scroll position
/// when a pane updates. While the screen is blank nothing changes, so nothing is redrawn;
/// the latest state is shown on waking.
pub struct Ui {
    window: MainWindow,
    view: Rc<RefCell<View>>,
}

struct View {
    window: MainWindow,
    pages: Rc<VecModel<PageData>>,
    shown: Vec<ShownPage>,
    language: Option<Language>,
    pending: Option<ClientState>,
    backlight: Box<dyn Backlight>,
}

struct ShownPage {
    page: Page,
    panes: Rc<VecModel<PaneData>>,
}

impl Ui {
    pub fn new(window: MainWindow, backlight: Box<dyn Backlight>) -> Self {
        let pages = Rc::new(VecModel::default());
        window.set_pages(pages.clone().into());
        window.set_client_api_version(API_VERSION as i32);
        window.set_version(env!("CARGO_PKG_VERSION").into());
        let mut view = View {
            window: window.clone_strong(),
            pages,
            shown: Vec::new(),
            language: None,
            pending: None,
            backlight,
        };
        view.select_language(Language::default());
        // it may still be off after a crash while blank
        view.switch_backlight(true);
        let view = Rc::new(RefCell::new(view));
        let weak = Rc::downgrade(&view);
        window.on_blanked_changed(move |blanked| {
            if let Some(view) = weak.upgrade() {
                view.borrow_mut().blanked_changed(blanked);
            }
        });
        Self { window, view }
    }

    pub fn window(&self) -> &MainWindow {
        &self.window
    }

    pub fn show(&self, state: &ClientState) {
        let mut view = self.view.borrow_mut();
        if self.window.get_blanked() {
            view.pending = Some(state.clone());
        } else {
            view.show(state);
        }
    }
}

impl View {
    fn blanked_changed(&mut self, blanked: bool) {
        self.switch_backlight(!blanked);
        if !blanked && let Some(state) = self.pending.take() {
            self.show(&state);
        }
    }

    fn switch_backlight(&mut self, on: bool) {
        if let Err(error) = self.backlight.set_on(on) {
            tracing::error!(on, "cannot switch the backlight: {error}");
        }
    }

    fn show(&mut self, state: &ClientState) {
        self.window.set_has_snapshot(state.snapshot.is_some());
        self.window.set_connection(match state.connection {
            Connection::Connecting => ConnectionState::Connecting,
            Connection::Connected => ConnectionState::Connected,
            Connection::Lost => ConnectionState::Lost,
            Connection::Incompatible(mismatch) => {
                self.window.set_server_api_version(mismatch.received as i32);
                ConnectionState::Incompatible
            }
        });
        if let Some(snapshot) = &state.snapshot {
            self.select_language(snapshot.settings.language);
            self.window.set_blank_timeout_seconds(
                i32::try_from(snapshot.settings.blank_timeout_seconds).unwrap_or(i32::MAX),
            );
            self.show_pages(&snapshot.pages);
        }
    }

    fn select_language(&mut self, language: Language) {
        if self.language == Some(language) {
            return;
        }
        let code = match language {
            Language::De => "de",
            // the source language of the @tr strings
            Language::En => "en",
        };
        match slint::select_bundled_translation(code) {
            Ok(()) => self.language = Some(language),
            Err(error) => tracing::error!("cannot switch the display to {code}: {error}"),
        }
    }

    fn show_pages(&mut self, pages: &[Page]) {
        let current = usize::try_from(self.window.get_current_page()).unwrap_or(0);
        let current_id = self.shown.get(current).map(|shown| shown.page.id.clone());

        for (i, page) in pages.iter().enumerate() {
            match self.shown.get_mut(i) {
                Some(shown) if shown.page.id == page.id => {
                    if shown.page.title != page.title {
                        self.pages
                            .set_row_data(i, page_data(page, shown.panes.clone()));
                    }
                    show_panes(&shown.panes, &shown.page.panes, &page.panes);
                    shown.page = page.clone();
                }
                shown => {
                    let panes = Rc::new(VecModel::from(
                        page.panes.iter().map(pane_data).collect::<Vec<_>>(),
                    ));
                    let row = page_data(page, panes.clone());
                    let new = ShownPage {
                        page: page.clone(),
                        panes,
                    };
                    match shown {
                        Some(shown) => {
                            *shown = new;
                            self.pages.set_row_data(i, row);
                        }
                        None => {
                            self.shown.push(new);
                            self.pages.push(row);
                        }
                    }
                }
            }
        }
        self.shown.truncate(pages.len());
        while self.pages.row_count() > pages.len() {
            self.pages.remove(self.pages.row_count() - 1);
        }

        // stay on the same page when pages are added, removed or reordered
        let current = current_id
            .and_then(|id| pages.iter().position(|page| page.id == id))
            .unwrap_or(current.min(pages.len().saturating_sub(1)));
        self.window.set_current_page(current as i32);
    }
}

fn show_panes(model: &VecModel<PaneData>, old: &[PaneView], new: &[PaneView]) {
    let same_panes = old.len() == new.len()
        && old
            .iter()
            .zip(new)
            .all(|(old, new)| old.instance_id == new.instance_id);
    if !same_panes {
        model.set_vec(new.iter().map(pane_data).collect::<Vec<_>>());
        return;
    }
    for (i, (old, new)) in old.iter().zip(new).enumerate() {
        if old != new {
            model.set_row_data(i, pane_data(new));
        }
    }
}

fn page_data(page: &Page, panes: Rc<VecModel<PaneData>>) -> PageData {
    PageData {
        id: page.id.0.as_str().into(),
        title: page.title.as_str().into(),
        panes: panes.into(),
    }
}

fn pane_data(pane: &PaneView) -> PaneData {
    // each layout kind fills its own field and leaves the others empty
    let (kind, text_lines, timetable) = match &pane.layout {
        Layout::Text { lines } => (
            LayoutKind::Text,
            model(lines.iter().map(line_data)),
            TimetableData::default(),
        ),
        Layout::Timetable(table) => (
            LayoutKind::Timetable,
            ModelRc::default(),
            timetable_data(table),
        ),
    };
    PaneData {
        id: pane.instance_id.0.as_str().into(),
        title: pane.title.as_str().into(),
        updated_at: pane
            .status
            .updated_at_text
            .as_deref()
            .unwrap_or_default()
            .into(),
        stale: pane.status.stale,
        refreshable: pane.status.refreshable,
        refreshing: pane.status.refreshing,
        error: pane.status.error_text.as_deref().unwrap_or_default().into(),
        kind,
        text_lines,
        timetable,
    }
}

fn line_data(line: &TextLine) -> LineData {
    match &line.detail {
        Some(detail) => LineData {
            text: line.text.as_str().into(),
            ..detail_data(detail)
        },
        None => LineData {
            text: line.text.as_str().into(),
            ..LineData::default()
        },
    }
}

fn detail_data(detail: &Detail) -> LineData {
    LineData {
        text: SharedString::default(),
        has_detail: true,
        detail_title: detail.title.as_str().into(),
        detail_lines: model(detail.lines.iter().map(|l| SharedString::from(l.as_str()))),
    }
}

fn timetable_data(table: &Timetable) -> TimetableData {
    TimetableData {
        weeks: model(table.weeks.iter().map(week_data)),
        current: i32::try_from(table.current).unwrap_or(0),
    }
}

fn week_data(table: &TimetableWeek) -> WeekData {
    WeekData {
        days: model(table.days.iter().map(|day| DayData {
            label: day.label.as_str().into(),
            today: day.today,
            note: day.note.as_deref().unwrap_or_default().into(),
        })),
        periods: model(table.periods.iter().map(|period| PeriodData {
            label: period.label.as_str().into(),
            time: period.time.as_str().into(),
        })),
        lessons: model(table.lessons.iter().map(lesson_data)),
    }
}

fn lesson_data(lesson: &TimetableLesson) -> LessonData {
    let int = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
    LessonData {
        day: int(lesson.day),
        period: int(lesson.period),
        span: int(lesson.span),
        lane: int(lesson.lane),
        lanes: int(lesson.lanes).max(1),
        subject: lesson.subject.as_str().into(),
        teacher: lesson.teacher.as_str().into(),
        room: lesson.room.as_str().into(),
        state: match lesson.state {
            infokiosk_protocol::LessonState::Regular => LessonState::Regular,
            infokiosk_protocol::LessonState::Changed => LessonState::Changed,
            infokiosk_protocol::LessonState::Cancelled => LessonState::Cancelled,
        },
        note: lesson.note,
        detail: detail_data(&lesson.detail),
    }
}

fn model<T: Clone + 'static>(items: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items.collect::<Vec<_>>()))
}
