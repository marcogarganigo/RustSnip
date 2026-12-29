# Contributing to RustSnip

Thanks for your interest in improving RustSnip. Bug reports, feature ideas, documentation fixes and pull requests are all welcome.

## Reporting bugs and proposing features

Open an issue on [GitHub](https://github.com/marcogarganigo/RustSnip/issues). A good report includes:

- What you did, what you expected and what happened instead
- Your Windows version (for example Windows 10 22H2 or Windows 11 24H2), display scaling and, if relevant, the active theme
- Steps to reproduce, with screenshots if the problem is visual
- The last lines of `%LOCALAPPDATA%\RustSnip\rustsnip.log` (or `RustSnipData\rustsnip.log` in portable mode), after checking that no personal information is in them

For feature requests, describe the problem you want to solve before describing the solution. Small, focused proposals are easier to discuss.

## Building and testing

Requirements: Windows 10/11, Rust 1.80+ with the MSVC toolchain and the Visual Studio Build Tools ("Desktop development with C++").

```powershell
cargo build --release   # binary in target\release\rustsnip.exe
cargo test              # unit tests
cargo clippy            # lints
cargo fmt --check       # formatting
```

Before opening a pull request, run `cargo fmt`, `cargo clippy` and `cargo test`, and try the app by hand on Windows.

## Pull requests

- Keep each pull request small and focused on one change. Explain **why** in the description.
- Match the existing style: native Win32 calls through the `windows` crate, Direct2D/DirectWrite drawing through `gfx.rs` and `widgets.rs`, Lucide icons from `icons.rs`.
- RustSnip has no web runtime. Do not add a webview, a browser engine or a heavy framework. Prefer the Windows APIs and the crates already in `Cargo.toml`; ask first if a new dependency is really needed.
- Do not add telemetry or network calls that run without the user asking for them.
- Say what you tested (Windows version, display scaling, which feature) and add a unit test when the change touches logic that can be tested without a screen.
- Update `README.md` if you add or change a user-facing feature or a default hotkey.

## Code of conduct

Be respectful and constructive. Harassment, personal attacks and discrimination are not acceptable. Maintainers may edit or remove comments, commits and contributions that do not follow these rules.

## License

By contributing, you agree that your contributions are licensed under the MIT License (see [LICENSE](LICENSE)).
