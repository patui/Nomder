# Systems-Rust compile-speed and stack-frame rules

[Issue #205](https://github.com/patui/Nomder/issues/205) records the systems-Rust conventions Nomder adopts from OpenCode's [`docs/rust-best-practices.md`](https://github.com/anomalyco/opencode/blob/d31628b0d7cfbd9cb68dad2ad7cdec9c70736371/packages/desktop/docs/rust-best-practices.md), adapted to this repository. They are review conventions, not a ban on tests: OpenCode's "no automated tests" rule is **not** adopted, and all Rust unit/integration tests and native UI replays stay.

These rules complement the local gate in [ARCHITECTURE_GUARDRAILS.md](ARCHITECTURE_GUARDRAILS.md) and the opt-in development profile in [DEV_FAST_BUILDS.md](DEV_FAST_BUILDS.md). They do not change Cargo profiles, linker flags, or the Windows stack reserve chosen for #194.

## Compile speed and codegen

1. **De-monomorphize generic entry points (inner-function split).** A generic public function is serialized into crate metadata and re-instantiated in every downstream crate and codegen unit. When a generic body (`impl Into<String>`, `AsRef<Path>`, `impl Read`) is roughly 15 lines or longer, keep the generic function as a short conversion shell and move the work into a private non-generic function. Keep tiny non-generic leaf getters `#[inline]` so non-LTO development builds can inline them.
2. **Erase chunked I/O and visitor callbacks.** Generic `<R: io::Read, W: io::Write>` readers/writers and non-SIMD `F: FnMut` walkers should delegate immediately to `&mut dyn io::Read`, `&mut dyn io::Write`, or `&mut dyn FnMut(..)`. Do this for buffered, chunked I/O; do not read one byte at a time through an unbuffered `&mut dyn Read`, and keep per-pixel or per-glyph inner loops monomorphic.
3. **Outline cold paths.** Move rare branches (error formatting, diagnostics, cache misses, growth) into `#[cold] #[inline(never)]` helpers so the fast path does not reserve their callee-saved registers and spill slots. Reserve `#[inline(always)]` for measured tiny leaf primitives.

## Stack frames

4. **Keep `Result` and hot enums small.** A large error payload inflates every `Result` returned up the call chain and pushes returns onto the caller stack. Box multi-field or `String`/`PathBuf`-heavy error payloads (`struct XError(Box<XErrorInner>)`) on hot paths, and box rare heavy enum variants. Any `size_of` assertion must be gated to 64-bit targets.
5. **Keep async frames compact.** Locals live across `.await` and awaited child futures are stored inline in the outer future. Scope large temporary stack buffers inside synchronous blocks before an `.await`, and wrap large cold sub-futures in `Box::pin`.
6. **Do not build multi-kilobyte values on the stack.** Large fixed buffers (for example a 16 KiB `[u8; 16384]`) and large structs belong on the heap (`vec!`, `Box`) when they sit in startup, UI event, or recursive paths. Use iterative traversal, or an explicit depth limit, for nested Markdown/Live Edit structures instead of unbounded recursion; `Drop` of deep linked structures should also be iterative.

## Detached stderr on Windows GUI launches

The desktop binary is a Windows GUI subsystem binary (`#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]`), so its standard error handle can be detached or invalid. `eprintln!` panics when the write fails (for example a broken pipe), which would turn a diagnostic into a crash. Production GUI code therefore writes diagnostics with `crate::diag_eprintln!` (defined in `crates/nomder-app/src/diagnostics.rs`), which ignores stderr I/O errors. Messages must stay free of private payloads: fixed text, error classifications, and typed values only. Dedicated test files and `#[cfg(test)]` modules may keep `eprintln!`. The local guard fails on a raw `eprintln!`/`eprint!` in production `nomder` sources.

## Audit notes (#194)

- #194 (Windows ARM64 debug startup stack overflow when opening a document) was fixed by [PR #233](https://github.com/patui/Nomder/pull/233): `build.rs` passes `/STACK:16777216` only for `aarch64-pc-windows-msvc` debug builds with `opt-level=0`. This change does not alter that reserve or any Cargo profile.
- Source audit on this change: no `#[cold]`/`#[inline(never)]` outlining exists yet; one `Box::pin(async move { .. })` is already used in `remote_images.rs`; `workspace/tab_rename/fs.rs` holds a 16 KiB stack buffer (`[0u8; 16384]`), which is acceptable outside deep startup recursion but should not be copied into startup frames; Live Edit image parenthesis scanning is iterative with a depth cap of 32. No unbounded recursion was identified in the startup path by this lexical audit; a frame-size measurement on Windows ARM64 debug remains the authoritative check for stack regressions.
- Compile/stack rules are conventions for review. They are deliberately not enforced by new compiler flags, so existing builds are unchanged.

## Lint policy decision

No `clippy.toml` `disallowed-methods` or `[workspace.lints]` table is added. Nomder has no shared clock/environment facade: the existing `std::env::var`/`var_os` and `SystemTime::now` calls sit in the actual platform boundaries (state/cache directory resolution in `nomder-core::recent`, startup flags in `app.rs`, logging timestamps in `app_log.rs`). Disallowing them would flag those legitimate boundaries, and introducing a facade is a separate design change outside #205. The stderr rule above is enforced by the Python guard instead.

## Static tables

OpenCode's `tables-check` compares duplicated hand-maintained registrations (story order, command order, locale keys). Nomder's editor command specs live in one table (`workspace/formatting/editor_commands.rs`), and the slash subset is already checked against `slash_label` by a Rust unit test there. No duplicated static table needing a new consistency check was found, so none was added.
