// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use std::cell::RefCell;
use std::rc::Rc;

use infokiosk_protocol::{
    API_VERSION, Departures, Detail, Language, Layout, Page, PaneView, TextLine, Timetable,
    TimetableLesson, TimetableWeek, WarningSeverity, Weather, WeatherIcon as Icon,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::backlight::Backlight;
use crate::calendar::{self, Calendars, RangeRequest, WeeksModel};
use crate::departures::{self, DepartureRequest};
use crate::state::{ClientState, Connection};

slint::include_modules!();

/// Keeps the window in step with the client state and switches the backlight with the
/// blank screen. Only rows that changed are replaced, so pages keep their scroll position
/// when a pane updates. While the screen is blank nothing changes, so nothing is redrawn;
/// the latest state is shown on waking.
pub struct Ui {
    window: MainWindow,
    view: Rc<RefCell<View>>,
    calendars: calendar::Shared,
    departures: departures::Shared,
}

struct View {
    window: MainWindow,
    pages: Rc<VecModel<PageData>>,
    shown: Vec<ShownPage>,
    language: Option<Language>,
    pending: Option<ClientState>,
    backlight: Box<dyn Backlight>,
    calendars: calendar::Shared,
    departures: departures::Shared,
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
        window.set_version(infokiosk_protocol::VERSION.into());
        let calendars = Calendars::new();
        connect_calendars(&window, &calendars);
        let departures = departures::Store::new();
        connect_departures(&window, &departures);
        let mut view = View {
            window: window.clone_strong(),
            pages,
            shown: Vec::new(),
            language: None,
            pending: None,
            backlight,
            calendars: calendars.clone(),
            departures: departures.clone(),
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
        Self {
            window,
            view,
            calendars,
            departures,
        }
    }

    pub fn window(&self) -> &MainWindow {
        &self.window
    }

    /// where the calendar views send the months they lack
    pub fn set_calendar_requests(
        &self,
        requests: tokio::sync::mpsc::UnboundedSender<RangeRequest>,
    ) {
        self.calendars.borrow_mut().set_requests(requests);
    }

    /// the answer to a [`RangeRequest`], `None` when it failed
    pub fn add_calendar_range(
        &self,
        request: &RangeRequest,
        calendar: Option<&infokiosk_protocol::Calendar>,
    ) {
        let changed = self.calendars.borrow_mut().add_range(
            &request.pane,
            request.from,
            request.to,
            calendar,
        );
        if changed {
            let weeks = self.calendars.borrow().weeks_model(&request.pane);
            calendars_changed(&self.window, weeks.into_iter());
        }
    }

    /// where the departures panes send the times they are asked for
    pub fn set_departure_requests(
        &self,
        requests: tokio::sync::mpsc::UnboundedSender<DepartureRequest>,
    ) {
        self.departures.borrow_mut().set_requests(requests);
    }

    /// the answer to a [`DepartureRequest`], `None` when it failed
    pub fn add_departures(&self, request: &DepartureRequest, departures: Option<&Departures>) {
        if self.departures.borrow_mut().add(request, departures) {
            departures_changed(&self.window);
        }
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
            self.show_calendars(snapshot.settings.language, &snapshot.pages);
            self.show_departures(&snapshot.pages);
            self.window.set_blank_timeout_seconds(
                i32::try_from(snapshot.settings.blank_timeout_seconds).unwrap_or(i32::MAX),
            );
            self.show_pages(&snapshot.pages);
        }
    }

    fn show_calendars(&mut self, language: Language, pages: &[Page]) {
        let shown: Vec<(&str, &infokiosk_protocol::Calendar)> = pages
            .iter()
            .flat_map(|page| &page.panes)
            .filter_map(|pane| match &pane.layout {
                Layout::Calendar(calendar) => Some((pane.instance_id.0.as_str(), &**calendar)),
                _ => None,
            })
            .collect();
        let mut weeks = Vec::new();
        let changed = {
            let mut calendars = self.calendars.borrow_mut();
            calendars.set_language(language);
            calendars.show(&shown, &mut weeks)
        };
        if changed {
            calendars_changed(&self.window, weeks.into_iter());
        }
    }

    fn show_departures(&mut self, pages: &[Page]) {
        let shown: Vec<(&str, &Departures)> = pages
            .iter()
            .flat_map(|page| &page.panes)
            .filter_map(|pane| match &pane.layout {
                Layout::Departures(departures) => {
                    Some((pane.instance_id.0.as_str(), &**departures))
                }
                _ => None,
            })
            .collect();
        if self.departures.borrow_mut().show(&shown) {
            departures_changed(&self.window);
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
    let (kind, text_lines, timetable, calendar_today) = match &pane.layout {
        Layout::Text { lines } => (
            LayoutKind::Text,
            model(lines.iter().map(line_data)),
            TimetableData::default(),
            0,
        ),
        Layout::Timetable(table) => (
            LayoutKind::Timetable,
            ModelRc::default(),
            timetable_data(table),
            0,
        ),
        Layout::Calendar(calendar) => (
            LayoutKind::Calendar,
            ModelRc::default(),
            TimetableData::default(),
            calendar.today.parse().map_or(0, calendar::day_number),
        ),
        Layout::Departures(_) => (
            LayoutKind::Departures,
            ModelRc::default(),
            TimetableData::default(),
            0,
        ),
        Layout::Weather(_) => (
            LayoutKind::Weather,
            ModelRc::default(),
            TimetableData::default(),
            0,
        ),
    };
    let weather = match &pane.layout {
        Layout::Weather(weather) => weather_data(weather),
        _ => WeatherData::default(),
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
        calendar_today,
        weather,
    }
}

fn weather_data(weather: &Weather) -> WeatherData {
    let direction = |degrees: Option<u16>| degrees.map_or(-1, i32::from);
    let now = &weather.now;
    WeatherData {
        place: weather.place.as_str().into(),
        warnings: model(weather.warnings.iter().map(|w| WeatherWarningData {
            level: match w.severity {
                WarningSeverity::Minor => 0,
                WarningSeverity::Moderate => 1,
                WarningSeverity::Severe => 2,
                WarningSeverity::Extreme => 3,
            },
            title: w.title.as_str().into(),
            time: w.time.as_str().into(),
            detail: detail_data(&w.detail),
        })),
        now: WeatherNowData {
            icon: weather_icon(now.icon),
            condition: now.condition.as_str().into(),
            temperature: now.temperature.as_str().into(),
            feels_like: now.feels_like.as_str().into(),
            wind: now.wind.as_str().into(),
            wind_direction: direction(now.wind_direction),
            gusts: now.gusts.as_str().into(),
            humidity: now.humidity.as_str().into(),
            pressure: now.pressure.as_str().into(),
            cloud_cover: now.cloud_cover.as_str().into(),
            precipitation: now.precipitation.as_str().into(),
            sunrise: now.sunrise.as_str().into(),
            sunset: now.sunset.as_str().into(),
        },
        hours: model(weather.hours.iter().map(|h| WeatherHourData {
            time: h.time.as_str().into(),
            icon: weather_icon(h.icon),
            temperature: h.temperature.as_str().into(),
            precipitation: h.precipitation.as_str().into(),
            probability: h.probability.as_str().into(),
            wind: h.wind.as_str().into(),
            wind_direction: direction(h.wind_direction),
        })),
        days: model(weather.days.iter().map(|d| WeatherDayData {
            label: d.label.as_str().into(),
            today: d.today,
            icon: weather_icon(d.icon),
            condition: d.condition.as_str().into(),
            max: d.max.as_str().into(),
            min: d.min.as_str().into(),
            precipitation: d.precipitation.as_str().into(),
            probability: d.probability.as_str().into(),
            wind: d.wind.as_str().into(),
            wind_direction: direction(d.wind_direction),
            sunrise: d.sunrise.as_str().into(),
            sunset: d.sunset.as_str().into(),
            detail: detail_data(&d.detail),
        })),
    }
}

fn weather_icon(icon: Icon) -> WeatherIcon {
    match icon {
        Icon::ClearDay => WeatherIcon::ClearDay,
        Icon::ClearNight => WeatherIcon::ClearNight,
        Icon::PartlyCloudyDay => WeatherIcon::PartlyCloudyDay,
        Icon::PartlyCloudyNight => WeatherIcon::PartlyCloudyNight,
        Icon::Overcast => WeatherIcon::Overcast,
        Icon::Fog => WeatherIcon::Fog,
        Icon::Drizzle => WeatherIcon::Drizzle,
        Icon::Rain => WeatherIcon::Rain,
        Icon::Sleet => WeatherIcon::Sleet,
        Icon::Snow => WeatherIcon::Snow,
        Icon::ShowersDay => WeatherIcon::ShowersDay,
        Icon::ShowersNight => WeatherIcon::ShowersNight,
        Icon::SnowShowersDay => WeatherIcon::SnowShowersDay,
        Icon::SnowShowersNight => WeatherIcon::SnowShowersNight,
        Icon::Thunderstorms => WeatherIcon::Thunderstorms,
        Icon::Hail => WeatherIcon::Hail,
        Icon::Unknown => WeatherIcon::Unknown,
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

pub(crate) fn detail_data(detail: &Detail) -> LineData {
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

/// The calendar views ask Rust for their layouts. Callbacks only read and update the
/// store; the window's properties change outside them.
fn connect_calendars(window: &MainWindow, calendars: &calendar::Shared) {
    let logic = window.global::<CalendarLogic>();
    let store = calendars.clone();
    logic.on_layout(move |pane, view, day, _revision| store.borrow_mut().layout(&pane, view, day));
    logic.on_shift(calendar::shift);
    let store = calendars.clone();
    logic.on_chips(move |pane, _revision| model(store.borrow().chips(&pane).into_iter()));
    let store = calendars.clone();
    logic.on_weeks(move |pane| calendar::weeks(&store, &pane));
    logic.on_week_row(calendar::week_row);
    logic.on_row_day(calendar::row_day);
    let store = calendars.clone();
    logic.on_row_title(move |pane, row| store.borrow().row_title(&pane, row).into());
    let store = calendars.clone();
    let weak = window.as_weak();
    logic.on_toggle(move |pane, index| {
        let changed = store
            .borrow_mut()
            .toggle(&pane, usize::try_from(index).unwrap_or(usize::MAX));
        if let (true, Some(window)) = (changed, weak.upgrade()) {
            let weeks = store.borrow().weeks_model(&pane);
            calendars_changed(&window, weeks.into_iter());
        }
    });
}

/// Callbacks only update the store; the revision makes the panes ask for their lists again.
fn connect_departures(window: &MainWindow, store: &departures::Shared) {
    let logic = window.global::<DepartureLogic>();
    let shared = store.clone();
    logic.on_list(move |pane, _revision| shared.borrow().list(&pane));
    let shared = store.clone();
    let weak = window.as_weak();
    logic.on_toggle(move |pane, line| {
        let changed = shared.borrow_mut().toggle(&pane, &line);
        if let (true, Some(window)) = (changed, weak.upgrade()) {
            departures_changed(&window);
        }
    });
    let shared = store.clone();
    let weak = window.as_weak();
    logic.on_show_all(move |pane| {
        let changed = shared.borrow_mut().show_all(&pane);
        if let (true, Some(window)) = (changed, weak.upgrade()) {
            departures_changed(&window);
        }
    });
    let shared = store.clone();
    let weak = window.as_weak();
    logic.on_go(move |pane, offset| {
        let changed = shared.borrow_mut().go(&pane, offset);
        if let (true, Some(window)) = (changed, weak.upgrade()) {
            departures_changed(&window);
        }
    });
}

fn departures_changed(window: &MainWindow) {
    let logic = window.global::<DepartureLogic>();
    logic.set_revision(logic.get_revision().wrapping_add(1));
}

/// lets the calendar views lay out again
fn calendars_changed(window: &MainWindow, weeks: impl Iterator<Item = Rc<WeeksModel>>) {
    let logic = window.global::<CalendarLogic>();
    logic.set_revision(logic.get_revision().wrapping_add(1));
    for model in weeks {
        model.changed();
    }
}

fn model<T: Clone + 'static>(items: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items.collect::<Vec<_>>()))
}
