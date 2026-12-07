// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! The departures panes. The snapshot holds the coming departures; for other times this
//! asks the server, and it keeps the lines picked on the kiosk until a restart.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use infokiosk_protocol::{Departure, Departures, Product};
use jiff::SignedDuration;
use jiff::civil::DateTime;
use slint::{ModelRc, SharedString, VecModel};
use tokio::sync::mpsc::UnboundedSender;

use crate::ui::{DepartureChip, DepartureList, DepartureProduct, DepartureRow, detail_data};

/// how far the buttons page, in minutes; the server answers for half a day back
/// and two days ahead
pub const MAX_BACK: i32 = 6 * 60;
pub const MAX_AHEAD: i32 = 24 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepartureRequest {
    pub pane: String,
    /// in the kiosk's time zone, to the minute
    pub at: DateTime,
}

pub type Shared = Rc<RefCell<Store>>;

#[derive(Default)]
pub struct Store {
    panes: HashMap<String, PaneState>,
    requests: Option<UnboundedSender<DepartureRequest>>,
}

#[derive(Default)]
struct PaneState {
    live: Option<Departures>,
    /// minutes from the live list's start, 0 follows the clock
    offset: i32,
    at: Option<DateTime>,
    answer: Option<Answer>,
    /// names of the lines picked, none picked shows all
    picked: Vec<String>,
}

impl PaneState {
    fn shows(&self, line: &str) -> bool {
        self.picked.is_empty() || self.picked.iter().any(|picked| picked == line)
    }
}

enum Answer {
    Loaded(Departures),
    Failed,
}

impl Store {
    pub fn new() -> Shared {
        Rc::new(RefCell::new(Self::default()))
    }

    pub fn set_requests(&mut self, requests: UnboundedSender<DepartureRequest>) {
        self.requests = Some(requests);
    }

    /// the departures of the snapshot; `true` when anything shown changed
    pub fn show(&mut self, shown: &[(&str, &Departures)]) -> bool {
        let before = self.panes.len();
        self.panes
            .retain(|id, _| shown.iter().any(|(shown_id, _)| shown_id == id));
        let mut changed = self.panes.len() != before;
        for (id, departures) in shown {
            let state = self.panes.entry((*id).to_owned()).or_default();
            if state.live.as_ref() != Some(*departures) {
                state.live = Some((*departures).clone());
                changed = true;
            }
        }
        changed
    }

    /// shows the departures from `offset` minutes after now; `true` when it changed
    pub fn go(&mut self, pane: &str, offset: i32) -> bool {
        let Some(state) = self.panes.get_mut(pane) else {
            return false;
        };
        let offset = offset.clamp(-MAX_BACK, MAX_AHEAD);
        if offset == state.offset {
            return false;
        }
        state.offset = offset;
        state.answer = None;
        state.at = None;
        if offset == 0 {
            return true;
        }
        let Some(from) = state
            .live
            .as_ref()
            .and_then(|live| live.from.parse::<DateTime>().ok())
        else {
            state.answer = Some(Answer::Failed);
            return true;
        };
        let Ok(at) = from.checked_add(SignedDuration::from_mins(i64::from(offset))) else {
            state.answer = Some(Answer::Failed);
            return true;
        };
        state.at = Some(at);
        let request = DepartureRequest {
            pane: pane.to_owned(),
            at,
        };
        let sent = self
            .requests
            .as_ref()
            .is_some_and(|requests| requests.send(request).is_ok());
        if !sent {
            state.answer = Some(Answer::Failed);
        }
        true
    }

    /// the answer to a [`DepartureRequest`], `None` when it failed; `true` when it is
    /// still the one shown
    pub fn add(&mut self, request: &DepartureRequest, departures: Option<&Departures>) -> bool {
        let Some(state) = self.panes.get_mut(&request.pane) else {
            return false;
        };
        if state.at != Some(request.at) {
            return false;
        }
        state.answer = Some(match departures {
            Some(departures) => Answer::Loaded(departures.clone()),
            None => Answer::Failed,
        });
        true
    }

    /// adds a line to the ones shown, or takes it away again; `true` when the pane exists
    pub fn toggle(&mut self, pane: &str, line: &str) -> bool {
        let Some(state) = self.panes.get_mut(pane) else {
            return false;
        };
        match state.picked.iter().position(|picked| picked == line) {
            Some(index) => {
                state.picked.remove(index);
            }
            None => state.picked.push(line.to_owned()),
        }
        true
    }

    /// `true` when lines were picked
    pub fn show_all(&mut self, pane: &str) -> bool {
        self.panes
            .get_mut(pane)
            .is_some_and(|state| !std::mem::take(&mut state.picked).is_empty())
    }

    pub fn list(&self, pane: &str) -> DepartureList {
        let Some(state) = self.panes.get(pane) else {
            return DepartureList::default();
        };
        let (departures, loading, failed) = if state.offset == 0 {
            (state.live.as_ref(), false, false)
        } else {
            match &state.answer {
                None => (None, true, false),
                Some(Answer::Loaded(departures)) => (Some(departures), false, false),
                Some(Answer::Failed) => (None, false, true),
            }
        };
        let rows: Vec<DepartureRow> = departures
            .into_iter()
            .flat_map(|departures| &departures.departures)
            .filter(|d| state.shows(&d.line))
            .map(row)
            .collect();
        let chips: Vec<DepartureChip> = state
            .live
            .iter()
            .flat_map(|live| &live.lines)
            .map(|line| DepartureChip {
                line: line.name.as_str().into(),
                product: product(line.product),
                shown: state.shows(&line.name),
            })
            .collect();
        DepartureList {
            stop: state
                .live
                .as_ref()
                .map(|live| SharedString::from(live.stop.as_str()))
                .unwrap_or_default(),
            offset: state.offset,
            time: state
                .at
                .map(|at| time_label(at, state.live.as_ref()))
                .unwrap_or_default(),
            loading,
            failed,
            empty: !loading && !failed && rows.is_empty(),
            rows: ModelRc::new(VecModel::from(rows)),
            lines: ModelRc::new(VecModel::from(chips)),
            picked: !state.picked.is_empty(),
        }
    }
}

/// "17:30", with the day when it is not the live list's
fn time_label(at: DateTime, live: Option<&Departures>) -> SharedString {
    let same_day = live
        .and_then(|live| live.from.parse::<DateTime>().ok())
        .is_some_and(|from| from.date() == at.date());
    if same_day {
        at.strftime("%H:%M").to_string().into()
    } else {
        at.strftime("%-d.%-m., %H:%M").to_string().into()
    }
}

fn row(departure: &Departure) -> DepartureRow {
    DepartureRow {
        line: departure.line.as_str().into(),
        product: product(departure.product),
        direction: departure.direction.as_str().into(),
        time: departure.time.as_str().into(),
        delay: departure.delay.unwrap_or(0),
        cancelled: departure.cancelled,
        platform: departure.platform.as_str().into(),
        note: departure.note,
        detail: detail_data(&departure.detail),
    }
}

fn product(product: Product) -> DepartureProduct {
    match product {
        Product::Suburban => DepartureProduct::Suburban,
        Product::Subway => DepartureProduct::Subway,
        Product::Tram => DepartureProduct::Tram,
        Product::Bus => DepartureProduct::Bus,
        Product::Ferry => DepartureProduct::Ferry,
        Product::Regional => DepartureProduct::Regional,
        Product::Express => DepartureProduct::Express,
        Product::Other => DepartureProduct::Other,
    }
}
