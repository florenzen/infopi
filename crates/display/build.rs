fn main() {
    // the crate dir, not ui/main.slint: only then slint-project.json (edition, main file) is loaded
    slint_build::compile(".").expect("failed to compile the Slint UI");
}
