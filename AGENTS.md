# Repository Guidelines

## Project Layout

- `crates/nano-installer-core`: shared bundle, declarative JSON (`ui_schema`) layout schema, `gpui-kit` runtime (`gpui-ui` feature), and Windows deployment runtime code; builder-only modules (`builder`, `config`, `icon`, `manifest`, `msi`, `version`, and `zip`) are gated behind the default `builder` feature.
- `crates/nano-installer-cli`: `nano-installer-native-x64.exe` project builder.
- `crates/nano-installer-gui`: Windows 10 (build 1803+) visual project builder powered by `gpui-kit`.
- `crates/nano-installer-plugin-sample`: reference Rust DLL plugin validating `include/nano_plugin.h`.
- `crates/nano-installer-stub-lzma`: 7z/LZMA installer runtime only (`nano-installer-core` with `default-features = false, features = ["gpui-ui"]`).
- `crates/nano-installer-stub-zlib`: ZIP/Deflate installer runtime only (`nano-installer-core` with `default-features = false, features = ["gpui-ui"]`).
- `crates/nano-installer-uninstaller`: uninstaller runtime without archive backends (`nano-installer-core` with `default-features = false, features = ["gpui-ui"]`).
- `examples/gpui-modern`: modern declarative JSON (`gpui-kit`) installer/uninstaller example.
- `examples/custom-skin`: custom-skinned frameless GPUI JSON validation project (`Prism Studio`); all example assets are original and MIT-licensed.
- `docs`: the documentation map, one file per language (`AGENTS.md`, `zh-CN/AGENTS.md`).
- `scripts`: the release build, the audits a change passes, and the PE compatibility checks.
- `site`: the published documentation site.

## Build And Test

- Format: `cargo fmt --all -- --check`
- Test: `cargo test --locked --workspace`
- Setup end-to-end suite: `.\scripts\run_e2e_setup.ps1`
- Lint: `cargo clippy --locked --workspace --all-targets -- -D warnings`
- Release: `.\scripts\build.ps1`
- Release plus Prism Studio setup: `.\scripts\build.ps1 -Project examples\custom-skin`
- Backend smoke test: `.\scripts\smoke_backends.ps1`
- Example-only rebuild: `.\target\release\nano-installer-native-x64.exe build --project examples\custom-skin`
- Setup screenshots: `.\scripts\capture_setup_snapshots.ps1`
- Release smoke test: `.\scripts\smoke_release.ps1 -Tag v<tag>` (checks a published release; `-SkipUi` on a machine with no desktop)

All published executables target `x86_64-pc-windows-msvc` (Windows 10 build 1803+ x64) on stable Rust. Do not introduce a 32-bit, ANSI, or Windows 7-only artifact.

## Change Boundaries

- Changes under `crates/**` or `scripts/build.ps1` require rebuilding the builder and all three stubs before rebuilding a setup.
- Changes limited to `examples/**` require only an example setup rebuild.
- Keep LZMA out of the ZIP and uninstaller crates, ZIP out of the LZMA and uninstaller crates, and archive dependencies out of the uninstaller.
- Keep `gpui-kit` GUI dependencies isolated from `nano-installer-cli`; do not reintroduce `eframe`, `egui`, or `winit`.
- Keep raw stubs free of icons and product resources; the builder injects them into generated executables only.
- Do not edit or commit generated files under `target/` or example `dist/` directories.

## Branches

`main` is the release line, and it takes no direct push.

- Branch first: a commit pushed straight to `main` is refused.
- Reach it through a pull request whose head passes the CI jobs: `Native Win10+ Test`, `Native Win10+ Build Tools`, `Native Win10+ Build Stubs`, and `Setup End to End`.
- `main` can be neither force-pushed nor deleted.

None of this is bypassable; the rules are in [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Documentation

- Read `docs/AGENTS.md` first: it maps each question to the page that answers it and names the machine-readable entry points.
- The site is the Astro project under `site/`, built with Cloudflare Nimbus. The Docs workflow packages `site/dist/` at `/docs/` and puts the project homepage at the root of the GitHub Pages artifact. English and Chinese docs are served at `/docs/<section>/<page>/` and `/docs/zh-CN/<section>/<page>/` on the project domain. Every section has an `index.mdx` landing page. Keep existing addresses working through Astro's legacy redirects and `site/scripts/package-pages.mjs`.
- Keep no index data by hand: the build writes `llms.txt`, `llms-full.txt`, `robots.txt`, `sitemap-index.xml` and a Markdown copy of every page from the content tree. The generator and its data file went with the docsify site.
- Write every page in both languages, and keep the map at the top of `docs/` (`docs/AGENTS.md`, `docs/zh-CN/AGENTS.md`). `scripts/audit_docs_languages.ps1` fails on a page whose twin is missing, or on a missing side of the map.
- A new page is its file under `site/src/content/`, its twin in the other tree, and a line in the sidebar list in `site/astro.config.ts`; the frontmatter `title` is what the sidebar and the index call it, so do not write the page's own heading again.
- `scripts/audit_docs_sidebar.ps1` holds the sidebar and the two content trees to each other. In `site/`, `pnpm build`, `pnpm typecheck` (`astro check`), `pnpm lint:docs` (`nimbus-docs lint`), and `scripts/audit_docs_links.ps1` validate frontmatter, types, Nimbus authoring rules, and rendered links/anchors.

## Verification

- Run the application manifest and embedded uninstaller audits for generated setups.
- Test archive extraction with real ZIP and 7z files after changing a backend.
- Treat generated setup size and per-stub size as release metrics; update documentation when they materially change.
- Capture the example setup's first page with `.\scripts\capture_setup_snapshots.ps1`, which checks it against the project's own layout. It needs a desktop session, and reading the PNGs with a model needs one running locally.
- Preserve unrelated worktree changes in the working tree.
