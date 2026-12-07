// SPDX-FileCopyrightText: 2026 Florian Lorenzen
// SPDX-License-Identifier: MIT

use slint_build::{CompilerConfiguration, DefaultTranslationContext};

fn main() {
    let config = CompilerConfiguration::new()
        .with_bundled_translations("ui/translations")
        // the extractor runs with --no-default-translation-context to match
        .with_default_translation_context(DefaultTranslationContext::None)
        // element IDs for the UI tests
        .with_debug_info(true);
    // the crate dir, not ui/main.slint: only then slint-project.json (edition, main file) is loaded
    slint_build::compile_with_config(".", config).expect("failed to compile the Slint UI");
}
