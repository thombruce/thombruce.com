# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Overview

Personal website for thombruce.com. One binary serves two frontends from a shared content source: an Axum (Rust) HTTP site rendering HTML, and an SSH/TUI frontend rendering text. The engine is **Sherwood** (`thombruce/sherwood`, checked out at `../sherwood`; extracted from this repo in #28, its pre-extraction history lives here), a git dependency pinned by tag in `Cargo.toml`. This repo is the site: its `content/`, its dynamic pages and layouts, and a `main.rs` calling the engine. Engine internals are documented in `../sherwood/CLAUDE.md`; styling comes from drizzle-css (`../drizzle`). The three evolve together. Page content is authored as Markdown; HTML pages are styled with the classless drizzle-css framework.

## Commands

- `cargo run` — start the server, listens on `0.0.0.0:$PORT` (default 3000)
- `cargo build` / `cargo build --release` — build
- `cargo test` — run tests (the site's; the engine's run in `../sherwood`)
- `cargo fmt` — format
- `cargo clippy` / `cargo clippy --all-targets` — lint (the latter also lints test code)

Rust edition 2024.

Tests live in `#[cfg(test)]` modules beside the code (`src/main.rs`, `src/layouts/project.rs`). The router is exercised by building `site().router()` and driving it with `tower`'s `oneshot` (no live port). They cover the real `content/`: it loads, every doc/listing is served, `/count` increments, `/echo` reflects the request, titles carry the site name, and the `project`/`projects` HTML and terminal versions. Test modules carry `#[allow(clippy::panic_in_result_fn)]` because assertions panic by design — the panic-restriction lints target the server, not tests.

### Working on the engine and stylesheet alongside the site

A gitignored `.cargo/config.toml` patches both to their sibling checkouts:

```toml
[patch."https://github.com/thombruce/sherwood"]
sherwood = { path = "../sherwood" }

# drizzle-css reaches the site through sherwood.
[patch.crates-io]
drizzle-css = { path = "../drizzle" }
```

With it, `cargo build`/`test` here use `../sherwood` and `../drizzle` as-is: no tag or release needed. CI and the Docker build don't see it and use the pinned tag and crates.io. Drizzle embeds its committed `dist/`, so after a `css/` edit run `cargo run --release --features build --bin drizzle-build` in `../drizzle` before the change shows here. Sherwood accepts any compatible `drizzle-css` 0.1.x, so a local Drizzle version bump still resolves.

**Gotcha:** while patched, Cargo rewrites `Cargo.lock`'s sherwood and drizzle-css entries to path sources. Don't commit that: `git checkout Cargo.lock`, or regenerate with the override moved aside.

To ship:
- **An engine change:** merge it in `thombruce/sherwood` (with merge commits, not squash, to keep the imported history), tag `v0.10.0-alpha.N`, and bump the tag here.
- **A stylesheet change:** release `drizzle-css` (CI publishes on release tags), then `cargo update -p drizzle-css` here. No Sherwood release is needed within 0.1.x.

## Architecture

Two frontends serve the same content from one binary. Content is **document-driven**: the structure of `content/` *is* the site (à la Nuxt Content). `content/index.md` → `/`, `content/about.md` → `/about`, and every subdirectory is a listing (`content/blog/` → `/blog`, `content/blog/hello.md` → `/blog/hello`). **Adding a page or section is dropping a file or directory in `content/`** (then rebuilding — the embed is compile-time). Routes, listings, nav (both frontends), and SSH keys all derive from the tree.

Engine (Sherwood, `../sherwood`): `Site::new(&CONTENT).route(path, factory).layout(DocLayout).index_layout(IndexLayout).serve()`. It walks the content tree (frontmatter, per-directory `required`/`sort`/`strict` schemas and `default_layout`/`default_index_layout`, all inherited per key; the root `index.md` doubles as site config, its `site` key is the `<title>` suffix), pre-renders every doc and listing at startup, serves `/style.css` (drizzle-css), the site's registered routes (which win over content at the same path), a 404, and a `www` → apex redirect; and serves the same content over SSH. It ships the `post` layout. It reads `PORT`/`SSH_PORT`/`SSH_HOST_KEY`. Public API for the site: `Content`, `Factory`, `page` (the HTML frame for dynamic pages), `DocLayout`/`IndexLayout`, `layouts` helpers, `markdown`, and a re-exported `ratatui`.

Site:

- `src/main.rs` — embeds `content/` and builds the `Site`: `Site::new(&CONTENT).route("/count", …).route("/echo", …).layout(project).index_layout(projects).serve()`; also the site-level tests (incl. the `project`/`projects` HTML and terminal versions).
- `src/layouts/` — the site's layouts (one file each, HTML and terminal versions side by side), built on the engine's public helpers and registered in `main.rs`: `project` (title + `language` · GitHub `repo` link — always `https://github.com/`-prefixed — + body; its `details_html`/`details_text` are shared with `projects`), `projects` (listing: each entry as a section with title, language/repo, first-paragraph summary). **Add one: new file + its `mod` line + `.layout()`/`.index_layout()` in `main.rs`.**
- `src/handlers/` — the site's dynamic pages: `count.rs`/`echo.rs` are `route(content)` factories rendering per request inside `sherwood::page` (the visit counter's `AtomicU64` lives in `count`'s closure).

Rendering: HTML uses maud (`html!`, compile-checked). Docs and listings are rendered **once at startup** (the router captures the strings); the dynamic pages (`/count`, `/echo`) render **per request**. Markdown is parsed with pulldown-cmark. The SSH path walks the same Markdown to text on demand. Styling is drizzle-css (classless — no classes in the markup), so the HTML is styled for free.

## Deployment

Deployed to **Fly.io** — one machine publishes HTTP (via `[http_service]`) and raw TCP `:22 → :2222` for SSH (via `[[services]]`). Build is the `Dockerfile` (multi-stage, non-root); config in `fly.toml`. Sherwood's `Site::serve` shuts down gracefully on SIGTERM/SIGINT. CI is `.github/workflows/ci.yml`: a `check` job (fmt, clippy `--all-targets`, test) runs on every push to `main` and on PRs; a `deploy` job `needs: check` and runs only on push to `main`, so a red check blocks the deploy. Deploy needs the `FLY_API_TOKEN` repo secret. `fly deploy` deploys manually.

Common flyctl commands:

- `fly logs` / `fly status` — tail logs / machine state (first stop when a deploy misbehaves)
- `fly deploy` — build + release from the local `Dockerfile`
- `fly ssh console` — shell into the machine (Fly's own admin SSH, separate from this app's SSH frontend)
- `fly certs add <host>` — provision a TLS cert (e.g. `www.thombruce.com`)
- `fly ips list` / `fly ips allocate-v4`

Deployment gotchas (all hit in practice):

- **SSH needs a dedicated IP** (`fly ips allocate-v4`, ~$2/mo) — shared IPv4 only routes HTTP/TLS, so raw TCP `:22` is unreachable without it.
- **glibc must match** between builder and runtime images, or the binary crash-loops with `GLIBC_x.y not found` — both are pinned to bookworm in the `Dockerfile`.
- **`www` needs its own cert** (`fly certs add www.thombruce.com`) even though Sherwood redirects it to the apex — the TLS handshake happens before the redirect can be sent. Also add a `www` CNAME.
- **Scale-to-zero** (`min_machines_running = 0`): a first SSH connection to a cold machine may time out; reconnect wakes it. Set to `1` for always-on.
- **SSH host key** is loaded from the `SSH_HOST_KEY` secret (an OpenSSH-format private key); set it (`fly secrets set SSH_HOST_KEY="$(cat keyfile)"`) so the fingerprint stays stable across deploys. If unset, Sherwood falls back to an ephemeral key (fine for local dev) — but then a redeploy changes the fingerprint and clients get `REMOTE HOST IDENTIFICATION HAS CHANGED`. Set once; a Fly secret persists across deploys.
- **`content/` must be in the build context** — all Markdown is embedded from `content/` with `include_dir!` at compile time, so the `Dockerfile` copies `content/` alongside `src/`. Sherwood is fetched by Cargo from its git tag during the build. New content appears once its file is committed and the image rebuilt.

## Linting

Strict clippy config in `Cargo.toml` `[lints.clippy]` (Sherwood carries the same set): panic-prone patterns (`unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `arithmetic_side_effects`, `as_conversions`, etc.) are **denied** — a long-running server must not panic. `pedantic`/`nursery` are `warn`. Propagate errors with `Result`/`?` instead of unwrapping; `cargo clippy` must be clean.
