// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use toml_edit::{Item, Value};

/// Assigning `value(..)` directly would drop the old value's decor, i.e. a
/// trailing comment like `= 600 # ten minutes`.
pub fn set_value(item: &mut Item, new: impl Into<Value>) {
    let mut new = new.into();
    if let Some(old) = item.as_value() {
        *new.decor_mut() = old.decor().clone();
    }
    *item = Item::Value(new);
}
