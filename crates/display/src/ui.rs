use std::cell::RefCell;
use std::rc::Rc;

use infokiosk_protocol::{API_VERSION, Language, Layout, Page, PaneView, TextLine};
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
    let (kind, text_lines) = match &pane.layout {
        Layout::Text { lines } => (LayoutKind::Text, model(lines.iter().map(line_data))),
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
        error: pane.status.error_text.as_deref().unwrap_or_default().into(),
        kind,
        text_lines,
    }
}

fn line_data(line: &TextLine) -> LineData {
    let (detail_title, detail_lines) = match &line.detail {
        Some(detail) => (
            detail.title.as_str().into(),
            model(detail.lines.iter().map(|l| SharedString::from(l.as_str()))),
        ),
        None => (SharedString::default(), ModelRc::default()),
    };
    LineData {
        text: line.text.as_str().into(),
        has_detail: line.detail.is_some(),
        detail_title,
        detail_lines,
    }
}

fn model<T: Clone + 'static>(items: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items.collect::<Vec<_>>()))
}
