// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

//! changes to `config.toml` and `secrets.toml` from the admin app, keeping the file's comments

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use infokiosk_protocol::admin::{
    AdminConfig, AdminPage, AdminPane, GeneralSettings, MovePane, NewPane, PageInput, PaneInput,
    SecretChange,
};
use tokio::sync::watch;
use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};

use crate::config::{Config, ConfigError, ConfigStore, Secrets, new_id, save_secrets, set_value};
use crate::locale::Message;
use crate::pane::{self, FieldKind};

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error("no such page")]
    NoSuchPage,
    #[error("no such pane")]
    NoSuchPane,
    #[error("the page still has panes")]
    PageNotEmpty,
    /// field paths relative to the changed object, like `settings.url` or `title`
    #[error("invalid input")]
    Invalid(Vec<(String, Message)>),
    #[error(transparent)]
    Storage(#[from] ConfigError),
}

/// Owns the config store and the secrets; every change is published at once,
/// so the runtime restarts panes and the display client updates.
pub struct ConfigAccess {
    data_dir: PathBuf,
    inner: Mutex<Inner>,
}

struct Inner {
    store: ConfigStore,
    secrets: watch::Sender<Arc<Secrets>>,
}

impl ConfigAccess {
    pub fn new(data_dir: &Path, store: ConfigStore, secrets: watch::Sender<Arc<Secrets>>) -> Self {
        Self {
            data_dir: data_dir.to_owned(),
            inner: Mutex::new(Inner { store, secrets }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("not poisoned")
    }

    pub fn config(&self) -> AdminConfig {
        let inner = self.lock();
        let secrets = inner.secrets.borrow().clone();
        admin_config(&inner.store.current(), &secrets)
    }

    pub fn set_general(&self, general: GeneralSettings) -> Result<AdminConfig, EditError> {
        let mut inner = self.lock();
        inner.edit("general.", |document| {
            let table = document["general"].or_insert(toml_edit::table());
            set_value(&mut table["language"], language_code(general.language));
            set_value(&mut table["time_zone"], general.time_zone.trim());
            set_value(
                &mut table["blank_timeout_seconds"],
                i64::from(general.blank_timeout_seconds),
            );
        })?;
        Ok(inner.view())
    }

    pub fn add_page(&self, input: PageInput) -> Result<AdminConfig, EditError> {
        let mut inner = self.lock();
        let config = inner.store.current();
        let id = unused_id(config.pages.iter().map(|page| page.id.0.as_str()));
        let prefix = format!("pages[{}].", config.pages.len());
        inner.edit(&prefix, |document| {
            let mut table = Table::new();
            table.insert("id", toml_edit::value(id));
            write_page(&mut table, &input);
            pages(document).push(table);
        })?;
        Ok(inner.view())
    }

    pub fn update_page(&self, id: &str, input: PageInput) -> Result<AdminConfig, EditError> {
        let mut inner = self.lock();
        let p = inner.page_index(id)?;
        inner.edit(&format!("pages[{p}]."), |document| {
            if let Some(table) = pages(document).get_mut(p) {
                write_page(table, &input);
            }
        })?;
        Ok(inner.view())
    }

    pub fn remove_page(&self, id: &str) -> Result<AdminConfig, EditError> {
        let mut inner = self.lock();
        let p = inner.page_index(id)?;
        if !inner.store.current().pages[p].panes.is_empty() {
            return Err(EditError::PageNotEmpty);
        }
        inner.edit("", |document| {
            pages(document).remove(p);
        })?;
        Ok(inner.view())
    }

    pub fn move_page(&self, id: &str, index: usize) -> Result<AdminConfig, EditError> {
        let mut inner = self.lock();
        let p = inner.page_index(id)?;
        inner.edit("", |document| {
            let pages = pages(document);
            let table = take(pages, p);
            insert(pages, index, table);
        })?;
        Ok(inner.view())
    }

    pub fn add_pane(&self, page: &str, new: NewPane) -> Result<AdminConfig, EditError> {
        let mut inner = self.lock();
        let p = inner.page_index(page)?;
        let Some(pane_type) = pane::find(&new.pane_type) else {
            return Err(EditError::Invalid(vec![(
                "type".to_owned(),
                Message::new("config-unknown-pane-type"),
            )]));
        };
        let config = inner.store.current();
        let id = unused_id(
            config
                .pages
                .iter()
                .flat_map(|page| &page.panes)
                .map(|pane| pane.id.0.as_str()),
        );
        let secrets = inner.pane_secrets(pane_type, &id, &new.pane.secrets)?;
        let settings = settings_table(&new.pane.settings);
        let prefix = format!("pages[{p}].panes[{}].", config.pages[p].panes.len());
        inner.edit(&prefix, |document| {
            let mut table = Table::new();
            table.insert("id", toml_edit::value(&id));
            table.insert("type", toml_edit::value(&new.pane_type));
            write_pane(&mut table, &new.pane, &settings);
            panes(page_table(document, p)).push(table);
        })?;
        inner.save_secrets(&self.data_dir, &id, secrets)?;
        Ok(inner.view())
    }

    pub fn update_pane(&self, id: &str, input: PaneInput) -> Result<AdminConfig, EditError> {
        let mut inner = self.lock();
        let (p, i) = inner.pane_index(id)?;
        let pane_type = inner.store.current().pages[p].panes[i].pane_type.clone();
        let pane_type = pane::find(&pane_type).ok_or(EditError::NoSuchPane)?;
        let secrets = inner.pane_secrets(pane_type, id, &input.secrets)?;
        let settings = settings_table(&input.settings);
        inner.edit(&format!("pages[{p}].panes[{i}]."), |document| {
            if let Some(table) = panes(page_table(document, p)).get_mut(i) {
                write_pane(table, &input, &settings);
            }
        })?;
        inner.save_secrets(&self.data_dir, id, secrets)?;
        Ok(inner.view())
    }

    pub fn move_pane(&self, id: &str, target: MovePane) -> Result<AdminConfig, EditError> {
        let mut inner = self.lock();
        let (p, i) = inner.pane_index(id)?;
        let to = inner.page_index(&target.page)?;
        inner.edit("", |document| {
            let table = take(panes(page_table(document, p)), i);
            insert(panes(page_table(document, to)), target.index, table);
        })?;
        Ok(inner.view())
    }

    pub fn remove_pane(&self, id: &str) -> Result<AdminConfig, EditError> {
        let mut inner = self.lock();
        let (p, i) = inner.pane_index(id)?;
        inner.edit("", |document| {
            take(panes(page_table(document, p)), i);
        })?;
        inner.save_secrets(&self.data_dir, id, None)?;
        Ok(inner.view())
    }
}

impl Inner {
    fn view(&self) -> AdminConfig {
        admin_config(&self.store.current(), &self.secrets.borrow())
    }

    fn page_index(&self, id: &str) -> Result<usize, EditError> {
        self.store
            .current()
            .pages
            .iter()
            .position(|page| page.id.0 == id)
            .ok_or(EditError::NoSuchPage)
    }

    fn pane_index(&self, id: &str) -> Result<(usize, usize), EditError> {
        let config = self.store.current();
        config
            .pages
            .iter()
            .enumerate()
            .find_map(|(p, page)| {
                let i = page.panes.iter().position(|pane| pane.id.0 == id)?;
                Some((p, i))
            })
            .ok_or(EditError::NoSuchPane)
    }

    /// Applies the edit, renumbers the tables and saves, if the result is valid.
    /// Errors under `prefix` are made relative to it.
    fn edit(&mut self, prefix: &str, edit: impl FnOnce(&mut DocumentMut)) -> Result<(), EditError> {
        let result = self.store.update(|document| {
            edit(document);
            renumber(document);
        });
        match result {
            Ok(_) => Ok(()),
            Err(ConfigError::Invalid { errors, .. }) => Err(EditError::Invalid(
                errors
                    .0
                    .into_iter()
                    .map(|error| {
                        let field = error
                            .path
                            .strip_prefix(prefix)
                            .map_or(error.path.clone(), str::to_owned);
                        (field, error.message)
                    })
                    .collect(),
            )),
            Err(other) => Err(other.into()),
        }
    }

    /// The pane's secrets after the changes, checked; `None` if it has none left.
    fn pane_secrets(
        &self,
        pane_type: &dyn pane::DynPaneType,
        id: &str,
        changes: &std::collections::BTreeMap<String, SecretChange>,
    ) -> Result<Option<toml::Table>, EditError> {
        let mut table = self
            .secrets
            .borrow()
            .0
            .iter()
            .find(|(instance, _)| instance.0 == id)
            .map(|(_, table)| table.clone())
            .unwrap_or_default();
        for (key, change) in changes {
            match change {
                SecretChange::Set(value) => {
                    table.insert(key.clone(), toml::Value::String(value.clone()));
                }
                SecretChange::Clear => {
                    table.remove(key);
                }
            }
        }
        let mut errors: Vec<_> = pane_type
            .validate_secrets(&table)
            .into_iter()
            .map(|(key, message)| (format!("secrets.{key}"), message))
            .collect();
        for field in pane_type.fields() {
            if field.kind == FieldKind::Secret && field.required && !table.contains_key(field.key) {
                errors.push((
                    format!("secrets.{}", field.key),
                    Message::new("config-required"),
                ));
            }
        }
        if !errors.is_empty() {
            return Err(EditError::Invalid(errors));
        }
        Ok((!table.is_empty()).then_some(table))
    }

    fn save_secrets(
        &mut self,
        data_dir: &Path,
        id: &str,
        table: Option<toml::Table>,
    ) -> Result<(), EditError> {
        let mut secrets = Secrets::clone(&self.secrets.borrow());
        let key = infokiosk_protocol::InstanceId(id.to_owned());
        let changed = match table {
            Some(table) => secrets.0.insert(key, table.clone()) != Some(table),
            None => secrets.0.remove(&key).is_some(),
        };
        if changed {
            save_secrets(data_dir, &secrets)?;
            self.secrets.send_replace(Arc::new(secrets));
        }
        Ok(())
    }
}

fn admin_config(config: &Config, secrets: &Secrets) -> AdminConfig {
    AdminConfig {
        general: GeneralSettings {
            language: config.general.language,
            time_zone: config.general.time_zone.clone(),
            blank_timeout_seconds: config.general.blank_timeout_seconds,
        },
        pages: config
            .pages
            .iter()
            .map(|page| AdminPage {
                id: page.id.0.clone(),
                title: page.title.clone(),
                enabled: page.enabled,
                panes: page
                    .panes
                    .iter()
                    .map(|pane| AdminPane {
                        id: pane.id.0.clone(),
                        pane_type: pane.pane_type.clone(),
                        title: pane.title.clone(),
                        enabled: pane.enabled,
                        settings: pane
                            .settings
                            .iter()
                            .map(|(key, value)| (key.clone(), toml_to_json(value)))
                            .collect(),
                        secrets_set: secrets
                            .0
                            .get(&pane.id)
                            .map(|table| table.keys().cloned().collect())
                            .unwrap_or_default(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn language_code(language: infokiosk_protocol::Language) -> &'static str {
    match language {
        infokiosk_protocol::Language::De => "de",
        infokiosk_protocol::Language::En => "en",
    }
}

fn unused_id<'a>(taken: impl Iterator<Item = &'a str>) -> String {
    let taken: HashSet<&str> = taken.collect();
    loop {
        let id = new_id();
        if !taken.contains(id.as_str()) {
            return id;
        }
    }
}

fn pages(document: &mut DocumentMut) -> &mut ArrayOfTables {
    let item = document
        .as_table_mut()
        .entry("pages")
        .or_insert(Item::ArrayOfTables(ArrayOfTables::new()));
    item.as_array_of_tables_mut()
        .expect("validated: pages is an array of tables")
}

/// `index` comes from the typed config, which was parsed from this document
fn page_table(document: &mut DocumentMut, index: usize) -> &mut Table {
    pages(document)
        .get_mut(index)
        .expect("page index from the parsed config")
}

fn panes(page: &mut Table) -> &mut ArrayOfTables {
    page.entry("panes")
        .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .expect("validated: panes is an array of tables")
}

fn take(tables: &mut ArrayOfTables, index: usize) -> Table {
    let mut all: Vec<Table> = std::mem::take(tables).into_iter().collect();
    let table = all.remove(index);
    *tables = all.into_iter().collect();
    table
}

/// at the end if `index` is past it
fn insert(tables: &mut ArrayOfTables, index: usize, table: Table) {
    let mut all: Vec<Table> = std::mem::take(tables).into_iter().collect();
    all.insert(index.min(all.len()), table);
    *tables = all.into_iter().collect();
}

/// `enabled` only written when false, as it is the default
fn set_enabled(table: &mut Table, enabled: bool) {
    if enabled {
        table.remove("enabled");
    } else {
        set_value(table.entry("enabled").or_insert(Item::None), false);
    }
}

fn write_page(table: &mut Table, input: &PageInput) {
    set_value(
        table.entry("title").or_insert(Item::None),
        input.title.trim(),
    );
    set_enabled(table, input.enabled);
}

fn write_pane(table: &mut Table, input: &PaneInput, settings: &toml::Table) {
    match input.title.as_deref().map(str::trim) {
        Some(title) if !title.is_empty() => {
            set_value(table.entry("title").or_insert(Item::None), title);
        }
        _ => {
            table.remove("title");
        }
    }
    set_enabled(table, input.enabled);
    write_settings(table, settings);
}

/// Keeps the form of an existing `settings` (inline or its own table) and the comments
/// of values that stay; new settings get an inline table.
fn write_settings(pane: &mut Table, settings: &toml::Table) {
    if settings.is_empty() {
        pane.remove("settings");
        return;
    }
    match pane.get_mut("settings").and_then(Item::as_table_like_mut) {
        Some(existing) => sync_table(existing, settings),
        None => {
            let inline: InlineTable = settings
                .iter()
                .map(|(key, value)| (key.as_str(), toml_to_edit(value)))
                .collect();
            pane.insert("settings", Item::Value(Value::InlineTable(inline)));
        }
    }
}

fn sync_table(table: &mut dyn TableLike, new: &toml::Table) {
    let old: Vec<String> = table.iter().map(|(key, _)| key.to_owned()).collect();
    for key in old.iter().filter(|key| !new.contains_key(*key)) {
        table.remove(key);
    }
    for (key, value) in new {
        match table.get_mut(key) {
            Some(item) => set_value(item, toml_to_edit(value)),
            None => {
                table.insert(key, Item::Value(toml_to_edit(value)));
            }
        }
    }
}

/// toml_edit writes tables sorted by their position in the parsed file, across all
/// levels; a moved or new table would land at its old place, possibly under another
/// page. Numbering them in document order keeps every table with its parent.
fn renumber(document: &mut DocumentMut) {
    fn visit(table: &mut Table, next: &mut isize) {
        for (_, item) in table.iter_mut() {
            match item {
                Item::Table(child) => {
                    child.set_position(Some(*next));
                    *next += 1;
                    visit(child, next);
                }
                Item::ArrayOfTables(array) => {
                    for child in array.iter_mut() {
                        child.set_position(Some(*next));
                        *next += 1;
                        visit(child, next);
                    }
                }
                _ => {}
            }
        }
    }
    let mut next = 1;
    visit(document.as_table_mut(), &mut next);
}

/// nulls are left out: an empty optional field
fn settings_table(settings: &serde_json::Map<String, serde_json::Value>) -> toml::Table {
    settings
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), json_to_toml(value)?)))
        .collect()
}

fn json_to_toml(value: &serde_json::Value) -> Option<toml::Value> {
    use serde_json::Value as J;
    Some(match value {
        J::Null => return None,
        J::Bool(b) => toml::Value::Boolean(*b),
        J::Number(n) => match n.as_i64() {
            Some(i) => toml::Value::Integer(i),
            None => toml::Value::Float(n.as_f64()?),
        },
        J::String(s) => toml::Value::String(s.clone()),
        J::Array(items) => toml::Value::Array(items.iter().filter_map(json_to_toml).collect()),
        J::Object(map) => toml::Value::Table(settings_table(map)),
    })
}

fn toml_to_json(value: &toml::Value) -> serde_json::Value {
    use serde_json::Value as J;
    match value {
        toml::Value::String(s) => J::String(s.clone()),
        toml::Value::Integer(i) => J::from(*i),
        toml::Value::Float(f) => J::from(*f),
        toml::Value::Boolean(b) => J::Bool(*b),
        toml::Value::Datetime(d) => J::String(d.to_string()),
        toml::Value::Array(items) => J::Array(items.iter().map(toml_to_json).collect()),
        toml::Value::Table(table) => J::Object(
            table
                .iter()
                .map(|(key, value)| (key.clone(), toml_to_json(value)))
                .collect(),
        ),
    }
}

fn toml_to_edit(value: &toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::from(s.as_str()),
        toml::Value::Integer(i) => Value::from(*i),
        toml::Value::Float(f) => Value::from(*f),
        toml::Value::Boolean(b) => Value::from(*b),
        toml::Value::Datetime(d) => Value::from(d.to_string()),
        toml::Value::Array(items) => Value::Array(items.iter().map(toml_to_edit).collect()),
        toml::Value::Table(table) => Value::InlineTable(
            table
                .iter()
                .map(|(key, value)| (key.as_str(), toml_to_edit(value)))
                .collect(),
        ),
    }
}
