# Agent instructions

## Formatting and linting for every file type

Every file type in the repo should have a formatter and a linter, enforced in pre-commit and mirrored in VS Code, as far as suitable tools are available with medium effort. When you add a file type that is not covered yet (a new language, template format or config format), you should set up the following in the same change:

1. **Pre-commit:** a format check and a lint check in `.pre-commit-config.yaml`.
2. **DevContainer:** both tools installed in the DevContainer and pinned to exact versions, the same way as the existing tools: `cargo install --locked` in the Dockerfile, `requirements-dev.txt`, `package.json`, or an apt package when no pinnable source exists.
3. **VS Code:** an extension added to `devcontainer.json` that
   - formats on save with the same result as the formatter hook (set `editor.defaultFormatter` and `editor.formatOnSave` for the language in `.vscode/settings.json`), and
   - shows lint findings from the same linter with the same config.
4. **One config per tool,** in a file both the hook and the extension read (like `.taplo.toml`, `.markdownlint.yaml`, `.yamllint.yaml`), never duplicated settings.
5. **Verify:** run the hooks on all files of that type and fix what they report.

Examples of the current setup:

- **Rust:** `cargo fmt` and `cargo clippy` in pre-commit, rust-analyzer in VS Code.
- **TOML:** `taplo fmt` and `taplo lint` in pre-commit, Even Better TOML in VS Code, both reading `.taplo.toml`.
- **Dockerfile:** dockerfmt and hadolint in pre-commit; in VS Code, dockerfmt through custom-local-formatters and hadolint through fnando linter.

Where no suitable tool exists, or only with disproportionate effort, partial coverage is fine; say what is missing. Example: `requirements-dev.txt` only gets sorted by `requirements-txt-fixer`, with no linter and no editor formatter, and that is ok.

## Comments in source code

Applies to all code and config files: Rust (including `///` and `//!` doc comments), Slint, TOML, YAML, JSON with comments, Dockerfiles, the `justfile`, shell scripts.

- **Only comment what is non-obvious or counterintuitive.** Explain _why_, a constraint, a workaround or a surprising behavior. Leave out anything a reader gets from the code itself, such as what a function does when its name already says it. When in doubt, leave the comment out.
- **Write short comments as fragments, not sentences.** Start with a lowercase letter, unless the word is always capitalized (Slint, Rust, Ctrl+C, a type name). No period at the end.
- **Keep them short.** One line is the norm.
- **Longer comments are occasionally fine.** When something really needs several sentences to explain, write proper sentences: capitalized, with full punctuation including the final period.
- **Delete stale comments** when changing the code they describe, and remove comments that only restate the code when you come across them.
- **`justfile` recipe comments** are help text shown by `just --list`. Each recipe keeps one, in the same fragment style.

Good:

```rust
// the crate dir, not ui/main.slint: only then slint-project.json (edition, main file) is loaded
slint_build::compile(".")?;
```

```dockerfile
# volume mount points must exist with the right owner, Docker would create them as root
```

```rust
// The live preview recompiles the .slint files at runtime and resets all properties
// set from Rust to their defaults. Re-apply the current state after each reload,
// otherwise the screen shows placeholders until the next update arrives.
```

Bad:

```rust
// Compile the UI.
slint_build::compile(".")?;
```

```rust
/// Returns the protocol version.
pub fn protocol_version() -> u32
```
