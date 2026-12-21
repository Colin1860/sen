//! Builds the web frontend with npm, so `cargo build` produces a complete binary.
//! Set SEN_SKIP_WEB=1 to skip it (a placeholder page is embedded instead).

use std::path::Path;
use std::process::Command;

fn main() {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("web");
    for p in ["src", "public", "index.html", "package.json", "package-lock.json", "vite.config.ts", "tsconfig.json"] {
        println!("cargo:rerun-if-changed=web/{p}");
    }
    println!("cargo:rerun-if-env-changed=SEN_SKIP_WEB");

    let dist = web.join("dist");
    if std::env::var_os("SEN_SKIP_WEB").is_some() {
        if !dist.join("index.html").exists() {
            std::fs::create_dir_all(&dist).unwrap();
            std::fs::write(dist.join("index.html"), "<!doctype html><p>Built with SEN_SKIP_WEB: no UI.</p>").unwrap();
        }
        return;
    }

    if !web.join("node_modules").exists() {
        npm(&web, &["ci", "--no-fund", "--no-audit"]);
    }
    npm(&web, &["run", "build"]);
}

fn npm(dir: &Path, args: &[&str]) {
    let out = Command::new("npm").args(args).current_dir(dir).output().unwrap_or_else(|e| {
        panic!("could not run npm ({e}). The web UI needs Node.js and npm to build; set SEN_SKIP_WEB=1 to build without it.")
    });
    if !out.status.success() {
        panic!(
            "npm {} failed:\n{}\n{}",
            args.join(" "),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
