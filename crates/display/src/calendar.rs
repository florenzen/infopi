// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The calendar views. The server sends the events of whole months; this lays them out
//! for the day, week and month views and asks for months the views need but lack.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use infokiosk_protocol::{Calendar, CalendarColor, Language};
use jiff::ToSpan;
use jiff::civil::{Date, DateTime, Time, date};
use slint::{Model, ModelNotify, ModelRc, ModelTracker, SharedString, VecModel};
use tokio::sync::mpsc::UnboundedSender;

use crate::ui::{
    CalendarChip, CalendarDay, CalendarItem, CalendarLayout, CalendarView, CalendarWeek, LineData,
    detail_data,
};

const EPOCH: Date = date(1970, 1, 1);
/// the first row of the continuous view, a Monday
const ORIGIN: Date = date(2000, 1, 3);
/// up to the end of 2059
pub const WEEK_ROWS: usize = 3130;
/// chips that fit into a day of the month view, and of the continuous view
const MONTH_CHIPS: usize = 2;
const SCROLL_CHIPS: usize = 3;
/// the hour grid shows at least this range
const FIRST_HOUR: i32 = 8;
const LAST_HOUR: i32 = 18;
/// a month whose request failed is not asked for again before this
const RETRY_AFTER: Duration = Duration::from_secs(30);

/// days from 1970-01-01, how the Slint side passes days around
pub fn day_number(day: Date) -> i32 {
    EPOCH.until(day).map_or(0, |span| span.get_days())
}

pub fn date_of(number: i32) -> Date {
    EPOCH.checked_add(number.days()).unwrap_or(EPOCH)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeRequest {
    pub pane: String,
    pub from: Date,
    pub to: Date,
}

type Month = (i16, i8);

fn month_of(day: Date) -> Month {
    (day.year(), day.month())
}

fn month_start((year, month): Month) -> Date {
    Date::new(year, month, 1).unwrap_or(EPOCH)
}

fn next_month(month: Month) -> Month {
    month_of(month_start(month).checked_add(1.month()).unwrap_or(EPOCH))
}

/// the months overlapping the days `from` until before `to`
fn months(from: Date, to: Date) -> Vec<Month> {
    let mut found = Vec::new();
    let mut month = month_of(from);
    while month_start(month) < to {
        found.push(month);
        month = next_month(month);
    }
    found
}

struct Event {
    calendar: usize,
    title: SharedString,
    all_day: bool,
    start: DateTime,
    /// exclusive; midnight of the day after for all-day events
    end: DateTime,
    detail: LineData,
}

impl Event {
    fn parse(event: &infokiosk_protocol::CalendarEvent) -> Option<Self> {
        let (start, end) = if event.all_day {
            let start: Date = event.start.parse().ok()?;
            let end: Date = event.end.parse().ok()?;
            (
                start.to_datetime(Time::midnight()),
                end.to_datetime(Time::midnight()),
            )
        } else {
            (event.start.parse().ok()?, event.end.parse().ok()?)
        };
        Some(Self {
            calendar: usize::try_from(event.calendar).ok()?,
            title: event.title.as_str().into(),
            all_day: event.all_day,
            start,
            end,
            detail: detail_data(&event.detail),
        })
    }

    fn overlaps(&self, from: Date, to: Date) -> bool {
        let (from, to) = (
            from.to_datetime(Time::midnight()),
            to.to_datetime(Time::midnight()),
        );
        self.start < to && (self.end > from || (self.end == self.start && self.start >= from))
    }

    fn key(&self) -> (DateTime, DateTime, usize, &str) {
        (self.start, self.end, self.calendar, self.title.as_str())
    }
}

struct PaneCalendar {
    /// as the snapshot sent it, to tell when it changes
    source: Calendar,
    today: Date,
    hidden: Vec<bool>,
    months: HashMap<Month, Vec<Rc<Event>>>,
    pending: HashSet<Month>,
    failed: HashMap<Month, Instant>,
    weeks: Option<Rc<WeeksModel>>,
}

impl PaneCalendar {
    fn new(source: &Calendar) -> Self {
        let mut pane = Self {
            source: source.clone(),
            today: EPOCH,
            hidden: Vec::new(),
            months: HashMap::new(),
            pending: HashSet::new(),
            failed: HashMap::new(),
            weeks: None,
        };
        pane.load(source);
        pane
    }

    /// Takes the snapshot's months and forgets the ones loaded separately: they come
    /// from older data and are asked for again when shown.
    fn load(&mut self, source: &Calendar) {
        self.source = source.clone();
        self.today = source.today.parse().unwrap_or(EPOCH);
        self.hidden.resize(source.calendars.len(), false);
        self.months.clear();
        self.pending.clear();
        self.failed.clear();
        self.insert(source);
    }

    /// the events of the months the calendar covers completely
    fn insert(&mut self, calendar: &Calendar) {
        let (Ok(from), Ok(to)) = (calendar.from.parse::<Date>(), calendar.to.parse::<Date>())
        else {
            return;
        };
        let events: Vec<Rc<Event>> = calendar
            .events
            .iter()
            .filter_map(Event::parse)
            .map(Rc::new)
            .collect();
        for month in months(from, to) {
            let start = month_start(month);
            let end = month_start(next_month(month));
            if start < from || end > to {
                continue;
            }
            let found = events
                .iter()
                .filter(|e| e.overlaps(start, end))
                .cloned()
                .collect();
            self.months.insert(month, found);
            self.pending.remove(&month);
            self.failed.remove(&month);
        }
    }

    /// The shown events overlapping the days, sorted by day, all-day ones first.
    /// Months not loaded yet are asked for; `true` means some are still missing.
    fn events(
        &mut self,
        pane: &str,
        from: Date,
        to: Date,
        requests: Option<&UnboundedSender<RangeRequest>>,
    ) -> (Vec<Rc<Event>>, bool) {
        let mut missing = Vec::new();
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        for month in months(from, to) {
            match self.months.get(&month) {
                Some(events) => {
                    for event in events {
                        if event.overlaps(from, to)
                            && !self.hidden.get(event.calendar).copied().unwrap_or(false)
                            && seen.insert(event.key())
                        {
                            found.push(event.clone());
                        }
                    }
                }
                None => missing.push(month),
            }
        }
        found.sort_by(|a, b| {
            (a.start.date(), !a.all_day, a.start, a.calendar).cmp(&(
                b.start.date(),
                !b.all_day,
                b.start,
                b.calendar,
            ))
        });
        let loading = !missing.is_empty();
        let now = Instant::now();
        let wanted: Vec<Month> = missing
            .into_iter()
            .filter(|m| !self.pending.contains(m))
            .filter(|m| self.failed.get(m).is_none_or(|at| now - *at > RETRY_AFTER))
            .collect();
        if let Some(requests) = requests {
            // consecutive months in one request
            let mut runs: Vec<(Month, Month)> = Vec::new();
            for month in wanted {
                match runs.last_mut() {
                    Some((_, last)) if next_month(*last) == month => *last = month,
                    _ => runs.push((month, month)),
                }
            }
            for (first, last) in runs {
                let request = RangeRequest {
                    pane: pane.to_owned(),
                    from: month_start(first),
                    to: month_start(next_month(last)),
                };
                if requests.send(request).is_ok() {
                    let mut month = first;
                    loop {
                        self.pending.insert(month);
                        if month == last {
                            break;
                        }
                        month = next_month(month);
                    }
                }
            }
        }
        (found, loading)
    }

    fn color(&self, calendar: usize) -> i32 {
        let color = self
            .source
            .calendars
            .get(calendar)
            .map_or(CalendarColor::Blue, |c| c.color);
        CalendarColor::ALL
            .iter()
            .position(|&c| c == color)
            .map_or(0, |i| i as i32)
    }
}

/// The calendars of all panes, shared by the window's callbacks. Callbacks run while
/// Slint evaluates bindings, so they must not touch the window's properties.
pub struct Calendars {
    panes: HashMap<String, PaneCalendar>,
    language: Language,
    requests: Option<UnboundedSender<RangeRequest>>,
}

pub type Shared = Rc<RefCell<Calendars>>;

impl Calendars {
    pub fn new() -> Shared {
        Rc::new(RefCell::new(Self {
            panes: HashMap::new(),
            language: Language::default(),
            requests: None,
        }))
    }

    pub fn set_requests(&mut self, requests: UnboundedSender<RangeRequest>) {
        self.requests = Some(requests);
    }

    pub fn set_language(&mut self, language: Language) {
        self.language = language;
    }

    /// `true` when anything shown changed; the weeks models to tell go to `changed`
    pub fn show(
        &mut self,
        calendars: &[(&str, &Calendar)],
        changed: &mut Vec<Rc<WeeksModel>>,
    ) -> bool {
        let before = self.panes.len();
        self.panes
            .retain(|id, _| calendars.iter().any(|(shown, _)| shown == id));
        let mut any = self.panes.len() != before;
        for &(id, calendar) in calendars {
            match self.panes.get_mut(id) {
                Some(pane) if pane.source == *calendar => {}
                Some(pane) => {
                    pane.load(calendar);
                    changed.extend(pane.weeks.clone());
                    any = true;
                }
                None => {
                    self.panes
                        .insert(id.to_owned(), PaneCalendar::new(calendar));
                    any = true;
                }
            }
        }
        any
    }

    /// The answer to a [`RangeRequest`], `None` when it failed. `true` when events
    /// arrived; a failed month is asked for again a while later.
    pub fn add_range(
        &mut self,
        id: &str,
        from: Date,
        to: Date,
        calendar: Option<&Calendar>,
    ) -> bool {
        let Some(pane) = self.panes.get_mut(id) else {
            return false;
        };
        let requested = months(from, to);
        for month in &requested {
            pane.pending.remove(month);
        }
        match calendar {
            Some(calendar) => {
                pane.insert(calendar);
                true
            }
            None => {
                let now = Instant::now();
                pane.failed.extend(requested.into_iter().map(|m| (m, now)));
                false
            }
        }
    }

    /// `true` when there is such a calendar
    pub fn toggle(&mut self, id: &str, calendar: usize) -> bool {
        let Some(hidden) = self
            .panes
            .get_mut(id)
            .and_then(|p| p.hidden.get_mut(calendar))
        else {
            return false;
        };
        *hidden = !*hidden;
        true
    }

    pub fn weeks_model(&self, id: &str) -> Option<Rc<WeeksModel>> {
        self.panes.get(id)?.weeks.clone()
    }

    pub fn chips(&self, id: &str) -> Vec<CalendarChip> {
        let Some(pane) = self.panes.get(id) else {
            return Vec::new();
        };
        pane.source
            .calendars
            .iter()
            .enumerate()
            .map(|(i, info)| CalendarChip {
                name: info.name.as_str().into(),
                color: pane.color(i),
                shown: !pane.hidden.get(i).copied().unwrap_or(false),
            })
            .collect()
    }

    pub fn layout(&mut self, id: &str, view: CalendarView, day: i32) -> CalendarLayout {
        let requests = self.requests.clone();
        let language = self.language;
        let Some(pane) = self.panes.get_mut(id) else {
            return CalendarLayout::default();
        };
        let day = date_of(day);
        let mut layout = match view {
            CalendarView::Day => time_grid(pane, id, day, day, language, requests.as_ref()),
            CalendarView::Week => {
                let monday = monday_of(day);
                let sunday = monday.checked_add(6.days()).unwrap_or(monday);
                time_grid(pane, id, monday, sunday, language, requests.as_ref())
            }
            CalendarView::Month => month_grid(pane, id, day, requests.as_ref()),
            CalendarView::Scroll => CalendarLayout::default(),
        };
        layout.weekdays = model(
            pane.source
                .labels
                .weekdays
                .iter()
                .map(|w| SharedString::from(w.as_str())),
        );
        layout
    }

    fn week(&mut self, id: &str, row: usize) -> CalendarWeek {
        let requests = self.requests.clone();
        let language = self.language;
        let Some(pane) = self.panes.get_mut(id) else {
            return CalendarWeek::default();
        };
        let monday = ORIGIN
            .checked_add(i32::try_from(row * 7).unwrap_or(0).days())
            .unwrap_or(ORIGIN);
        let sunday = monday.checked_add(7.days()).unwrap_or(monday);
        let (events, _) = pane.events(id, monday, sunday, requests.as_ref());
        let days = (0..7)
            .filter_map(|i| monday.checked_add(i.days()).ok())
            .map(|day| {
                let label = if day.day() == 1 {
                    month_start_label(&pane.source, day, language)
                } else {
                    day.day().to_string()
                };
                day_cell(pane, &events, day, label, false, SCROLL_CHIPS)
            });
        CalendarWeek { days: model(days) }
    }

    pub fn row_title(&self, id: &str, row: i32) -> String {
        let Some(pane) = self.panes.get(id) else {
            return String::new();
        };
        // the month most of the row's days are in
        let thursday = date_of(row_day(row)).checked_add(3.days()).unwrap_or(EPOCH);
        month_title(&pane.source, thursday)
    }
}

/// all weeks of the continuous view, laid out when Slint shows them
pub struct WeeksModel {
    pane: String,
    store: Weak<RefCell<Calendars>>,
    notify: ModelNotify,
}

impl WeeksModel {
    /// every row may have changed; only the shown ones are laid out again
    pub fn changed(&self) {
        for row in 0..WEEK_ROWS {
            self.notify.row_changed(row);
        }
    }
}

impl Model for WeeksModel {
    type Data = CalendarWeek;

    fn row_count(&self) -> usize {
        WEEK_ROWS
    }

    fn row_data(&self, row: usize) -> Option<CalendarWeek> {
        if row >= WEEK_ROWS {
            return None;
        }
        let store = self.store.upgrade()?;
        // empty rather than a panic if Slint asks while the store is busy
        let mut store = store.try_borrow_mut().ok()?;
        Some(store.week(&self.pane, row))
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

/// the same model for a pane each time, so the list keeps its place
pub fn weeks(shared: &Shared, id: &str) -> ModelRc<CalendarWeek> {
    let mut store = shared.borrow_mut();
    let Some(pane) = store.panes.get_mut(id) else {
        return ModelRc::default();
    };
    let model = pane
        .weeks
        .get_or_insert_with(|| {
            Rc::new(WeeksModel {
                pane: id.to_owned(),
                store: Rc::downgrade(shared),
                notify: ModelNotify::default(),
            })
        })
        .clone();
    ModelRc::from(model)
}

pub fn shift(view: CalendarView, day: i32, steps: i32) -> i32 {
    let day = date_of(day);
    let moved = match view {
        CalendarView::Day => day.checked_add(steps.days()),
        CalendarView::Week | CalendarView::Scroll => day.checked_add((steps * 7).days()),
        CalendarView::Month => day.first_of_month().checked_add(steps.months()),
    };
    day_number(moved.unwrap_or(day))
}

pub fn week_row(day: i32) -> i32 {
    ORIGIN
        .until(date_of(day))
        .map_or(0, |span| span.get_days().div_euclid(7))
        .clamp(0, WEEK_ROWS as i32 - 1)
}

pub fn row_day(row: i32) -> i32 {
    day_number(
        ORIGIN
            .checked_add((row.clamp(0, WEEK_ROWS as i32 - 1) * 7).days())
            .unwrap_or(ORIGIN),
    )
}

fn monday_of(day: Date) -> Date {
    day.checked_sub(i32::from(day.weekday().to_monday_zero_offset()).days())
        .unwrap_or(day)
}

fn weekday(source: &Calendar, day: Date) -> &str {
    let index = usize::try_from(day.weekday().to_monday_zero_offset()).unwrap_or(0);
    source.labels.weekdays.get(index).map_or("", String::as_str)
}

fn month_name(source: &Calendar, day: Date) -> &str {
    let index = usize::try_from(day.month() - 1).unwrap_or(0);
    source.labels.months.get(index).map_or("", String::as_str)
}

fn month_title(source: &Calendar, day: Date) -> String {
    format!("{} {}", month_name(source, day), day.year())
}

fn month_start_label(source: &Calendar, day: Date, language: Language) -> String {
    match language {
        Language::De => format!("{}. {}", day.day(), month_name(source, day)),
        Language::En => format!("{} {}", month_name(source, day), day.day()),
    }
}

/// like "Sa., 5. Dezember 2026"
fn day_title(source: &Calendar, day: Date, language: Language) -> String {
    let (weekday, month) = (weekday(source, day), month_name(source, day));
    match language {
        Language::De => format!("{weekday}, {}. {month} {}", day.day(), day.year()),
        Language::En => format!("{weekday}, {month} {}, {}", day.day(), day.year()),
    }
}

/// like "7.–13. Dezember 2026" or "30. November – 6. Dezember 2026"
fn week_title(source: &Calendar, first: Date, last: Date, language: Language) -> String {
    let (m1, m2) = (month_name(source, first), month_name(source, last));
    let (d1, d2, y1, y2) = (first.day(), last.day(), first.year(), last.year());
    match language {
        Language::De if y1 != y2 => format!("{d1}. {m1} {y1} – {d2}. {m2} {y2}"),
        Language::De if first.month() != last.month() => format!("{d1}. {m1} – {d2}. {m2} {y2}"),
        Language::De => format!("{d1}.–{d2}. {m2} {y2}"),
        Language::En if y1 != y2 => format!("{m1} {d1}, {y1} – {m2} {d2}, {y2}"),
        Language::En if first.month() != last.month() => format!("{m1} {d1} – {m2} {d2}, {y2}"),
        Language::En => format!("{m1} {d1}–{d2}, {y2}"),
    }
}

/// like "Mo. 30." in the day and week views
fn column_label(source: &Calendar, day: Date, language: Language) -> String {
    match language {
        Language::De => format!("{} {}.", weekday(source, day), day.day()),
        Language::En => format!("{} {}", weekday(source, day), day.day()),
    }
}

fn clock(at: DateTime) -> String {
    format!("{:02}:{:02}", at.hour(), at.minute())
}

fn time_range(event: &Event) -> String {
    if event.end == event.start {
        clock(event.start)
    } else {
        format!("{}–{}", clock(event.start), clock(event.end))
    }
}

fn item(pane: &PaneCalendar, event: &Event) -> CalendarItem {
    CalendarItem {
        title: event.title.clone(),
        time: if event.all_day {
            SharedString::new()
        } else {
            clock(event.start).into()
        },
        all_day: event.all_day,
        color: pane.color(event.calendar),
        detail: event.detail.clone(),
        lanes: 1,
        span: 1,
        ..CalendarItem::default()
    }
}

/// minutes since midnight of `day`, which may be before it or the next day
fn minutes_into(day: Date, at: DateTime) -> i64 {
    day.to_datetime(Time::midnight())
        .until(at)
        .ok()
        .and_then(|span| span.total(jiff::Unit::Minute).ok())
        .map_or(0, |minutes| minutes as i64)
}

fn time_grid(
    pane: &mut PaneCalendar,
    id: &str,
    first: Date,
    last: Date,
    language: Language,
    requests: Option<&UnboundedSender<RangeRequest>>,
) -> CalendarLayout {
    let end = last.checked_add(1.day()).unwrap_or(last);
    let (events, loading) = pane.events(id, first, end, requests);
    let days: Vec<Date> = (0..)
        .map_while(|i| first.checked_add(i.days()).ok().filter(|d| *d <= last))
        .collect();

    // all-day events as bars, each in the first row free over its days
    let mut rows: Vec<usize> = Vec::new();
    let mut all_day = Vec::new();
    for event in events.iter().filter(|e| e.all_day) {
        let column = |at: DateTime| {
            days.iter()
                .position(|d| d.to_datetime(Time::midnight()) >= at)
                .unwrap_or(days.len())
        };
        let start = column(event.start);
        let stop = column(event.end).max(start + 1).min(days.len());
        let row = rows
            .iter()
            .position(|&free| free <= start)
            .unwrap_or(rows.len());
        if row == rows.len() {
            rows.push(0);
        }
        rows[row] = stop;
        all_day.push(CalendarItem {
            column: start as i32,
            span: (stop - start) as i32,
            row: row as i32,
            ..item(pane, event)
        });
    }

    // timed events cut into one piece per day
    struct Piece {
        column: usize,
        from: i64,
        to: i64,
        starts_here: bool,
        event: Rc<Event>,
    }
    let mut pieces = Vec::new();
    for (column, day) in days.iter().enumerate() {
        for event in events.iter().filter(|e| !e.all_day) {
            let next = day.checked_add(1.day()).unwrap_or(*day);
            if !event.overlaps(*day, next) {
                continue;
            }
            let from = minutes_into(*day, event.start).max(0);
            let to = minutes_into(*day, event.end).min(24 * 60).max(from);
            pieces.push(Piece {
                column,
                from,
                to,
                starts_here: event.start.date() == *day,
                event: event.clone(),
            });
        }
    }
    let first_hour = pieces
        .iter()
        .filter(|p| p.starts_here)
        .map(|p| (p.from / 60) as i32)
        .min()
        .unwrap_or(FIRST_HOUR)
        .min(FIRST_HOUR);
    let last_hour = pieces
        .iter()
        .map(|p| ((p.to + 59) / 60) as i32)
        .max()
        .unwrap_or(LAST_HOUR)
        .max(LAST_HOUR);

    let mut timed = Vec::new();
    for column in 0..days.len() {
        let mut group: Vec<(&Piece, usize)> = Vec::new();
        let mut lane_ends: Vec<i64> = Vec::new();
        let mut group_end = i64::MIN;
        let mut flush = |group: &mut Vec<(&Piece, usize)>, lanes: usize| {
            for (piece, lane) in group.drain(..) {
                let start = (piece.from - i64::from(first_hour) * 60).max(0);
                let length = (piece.to - i64::from(first_hour) * 60).max(0) - start;
                timed.push(CalendarItem {
                    time: time_range(&piece.event).into(),
                    column: column as i32,
                    start: start as f32 / 60.0,
                    length: length as f32 / 60.0,
                    lane: lane as i32,
                    lanes: lanes.max(1) as i32,
                    ..item(pane, &piece.event)
                });
            }
        };
        for piece in pieces.iter().filter(|p| p.column == column) {
            // a piece that starts after all others ended begins a new group of lanes
            if piece.from >= group_end && !group.is_empty() {
                let lanes = lane_ends.len();
                flush(&mut group, lanes);
                lane_ends.clear();
            }
            let end = piece.to.max(piece.from + 15);
            let lane = match lane_ends.iter().position(|&e| e <= piece.from) {
                Some(lane) => lane,
                None => {
                    lane_ends.push(0);
                    lane_ends.len() - 1
                }
            };
            lane_ends[lane] = end;
            group_end = if group.is_empty() {
                end
            } else {
                group_end.max(end)
            };
            group.push((piece, lane));
        }
        let lanes = lane_ends.len();
        flush(&mut group, lanes);
    }

    let source = &pane.source;
    let title = if days.len() == 1 {
        day_title(source, first, language)
    } else {
        week_title(source, first, last, language)
    };
    CalendarLayout {
        title: title.into(),
        has_today: days.contains(&pane.today),
        loading,
        days: model(days.iter().map(|&day| CalendarDay {
            label: column_label(source, day, language).into(),
            day: day_number(day),
            today: day == pane.today,
            ..CalendarDay::default()
        })),
        all_day: model(all_day.into_iter()),
        all_day_rows: rows.len() as i32,
        timed: model(timed.into_iter()),
        first_hour,
        hours: last_hour - first_hour,
        ..CalendarLayout::default()
    }
}

fn day_cell(
    pane: &PaneCalendar,
    events: &[Rc<Event>],
    day: Date,
    label: String,
    outside: bool,
    chips: usize,
) -> CalendarDay {
    let next = day.checked_add(1.day()).unwrap_or(day);
    let on_day: Vec<&Rc<Event>> = events.iter().filter(|e| e.overlaps(day, next)).collect();
    CalendarDay {
        label: label.into(),
        day: day_number(day),
        today: day == pane.today,
        outside,
        items: model(on_day.iter().take(chips).map(|e| item(pane, e))),
        more: on_day.len().saturating_sub(chips) as i32,
    }
}

fn month_grid(
    pane: &mut PaneCalendar,
    id: &str,
    day: Date,
    requests: Option<&UnboundedSender<RangeRequest>>,
) -> CalendarLayout {
    let month = day.first_of_month();
    let first = monday_of(month);
    let end = first.checked_add(42.days()).unwrap_or(first);
    let (events, loading) = pane.events(id, first, end, requests);
    let days = (0..42)
        .filter_map(|i| first.checked_add(i.days()).ok())
        .map(|d| {
            let outside = d.month() != month.month();
            day_cell(pane, &events, d, d.day().to_string(), outside, MONTH_CHIPS)
        })
        .collect::<Vec<_>>();
    CalendarLayout {
        title: month_title(&pane.source, month).into(),
        has_today: month_of(pane.today) == month_of(month),
        loading,
        days: model(days.into_iter()),
        ..CalendarLayout::default()
    }
}

fn model<T: Clone + 'static>(items: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items.collect::<Vec<_>>()))
}
