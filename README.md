<p align="center">
  <img src="docs/logo.svg" width="128" alt="">
</p>

<h1 align="center">Chihiro <code>sen</code></h1>

<p align="center">
  A calm, local review tool for merge requests.<br>
  It sorts every changed line into what only moved, what only looks different, and what you really need to read.
</p>

<p align="center">
  <a href="https://github.com/Colin1860/sen/actions/workflows/ci.yml"><img src="https://github.com/Colin1860/sen/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="License: MIT OR Apache-2.0">
  <img src="https://img.shields.io/badge/rust-1.97-orange" alt="Rust 1.97">
</p>

![A changed function, before and after, with what to know about it](docs/screenshots/change.png)

## Why

Most of a big diff is noise: functions moved to another file, renames, reformatting, import shuffles. `sen` proves which changes are only that, files them away, and leaves you with a short list of changes that need reading. It never hides a line: anything it cannot explain lands in **Needs reading**.

- **Moved, renamed, cosmetic, imports only:** checked, not guessed. A moved function says "every line has the same text", and warns when a name now resolves to something else (say, `Instant` from `tokio` instead of `std`).
- **Effects for Rust:** on request, `sen` builds both versions and shows what each changed function can now do: take locks, wait, make system calls, panic, allocate. It points out new critical sections and lock orders that could deadlock.
- **Your own notes and progress:** mark changes as read and leave private notes. They survive new pushes to the MR.
- **Context:** whole-file view, go to definition, callers, a file tree, recent history of each item.
- **Read-only and local:** it never writes to GitLab and runs on `127.0.0.1` only.

![A function moved to another file, with a caveat about an import](docs/screenshots/moved.png)

## Try it

You need Rust 1.97 (`rustup` picks it up from `rust-toolchain.toml`), Node.js 22 with npm (for the web page, built by `cargo`), and git.

```sh
git clone https://github.com/Colin1860/sen && cd sen
cargo install --path crates/sen-app     # installs `sen`

# A small demo repository with a made-up merge request:
examples/demo-mr.sh /tmp/tile-cache
cd /tmp/tile-cache && sen --range main...move-eviction
```

Your browser opens the review. `j` / `k` step through changes, `m` marks one as read, `n` adds a note.

## Use it

Run `sen` inside a clone of the project:

```sh
sen https://gitlab.example.com/group/project/-/merge_requests/42   # a GitLab MR
sen --range main...my-branch                                       # any two commits
sen                                                                # the dashboard of past reviews
sen --range A..B --text                                            # a summary in the terminal (or --json)
```

For private GitLab projects, `sen` uses `GITLAB_TOKEN` (scope `read_api`), or the token the `glab` CLI has stored. The token is only sent to that GitLab host and is never written to disk.

### Safety

- The review page listens on loopback only, with a random token per run, a strict CSP and no external requests.
- Your checkout is never touched. Commits are exported to `~/.cache/sen`, which is pruned automatically.
- Nothing is built until you click **Build and analyse**. Building runs the MR's build scripts and macros, so it runs without your credentials in the environment, offline unless you allow downloads.

## Status

A personal project, young and opinionated. Rust is analysed in depth; YAML, Nix and Python changes are shown but mostly land in Needs reading. Effects analysis needs a crate that builds with `cargo` on your machine. The full design, including what is not built yet, is in [DESIGN.md](DESIGN.md).

## Building from source

```sh
cargo test --workspace          # Rust tests (some build a tiny crate offline)
cd crates/sen-app/web && npm ci && npx svelte-check   # frontend types
```

`SEN_SKIP_WEB=1 cargo build` builds without Node, with a placeholder page.

| Crate | What |
|---|---|
| `sen-core` | the model and the checks that explain changes |
| `sen-backend-sem` | proposes moves and renames, via [`sem-core`](https://crates.io/crates/sem-core) |
| `sen-repo` | reading git |
| `sen-gitlab` | reading merge requests |
| `sen-store` | notes and progress (SQLite) |
| `jiro` | effects: reads LLVM IR and follows calls |
| `sen-app` | the `sen` command and the review page (axum, Svelte, Monaco) |

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT) at your option.

*Chihiro and `sen` are named after Studio Ghibli's* Spirited Away *as a fan homage. This project is not affiliated with Studio Ghibli.*
