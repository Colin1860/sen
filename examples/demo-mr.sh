#!/bin/sh
# Builds a small git repository with an MR-like branch to try sen on. It mirrors the mockup
# ("Move tile eviction out of the request path"):
#
#   insert    cache.rs       now takes a lock                  -> needs reading
#   sweep     eviction.rs    edited                            -> needs reading
#   evict     moved cache.rs -> eviction.rs, Instant from tokio -> Moved, import caveat
#   tile_key  renamed from key_hash                            -> Renamed
#   with_age  config.rs reformatted                            -> Cosmetic
#   .gitlab-ci.yml  one key changed                            -> needs reading (YAML not checked yet)
#
# Usage: examples/demo-mr.sh <new directory>
#        cd <dir> && sen --range main...move-eviction
set -eu
[ $# -eq 1 ] || { echo "usage: $0 <new directory>" >&2; exit 2; }
[ ! -e "$1" ] || { echo "$1 already exists" >&2; exit 1; }
mkdir -p "$1/src" && cd "$1"

g() { git -c user.name=demo -c user.email=demo@example.invalid -c commit.gpgsign=false "$@"; }
g init -q -b main

cat > src/cache.rs <<'EOF'
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::encoder::Encoder;

pub type Tiles = HashMap<TileKey, Entry>;

pub struct Cache {
    map: Tiles,
    encoder: Encoder,
    max_age: Duration,
}

impl Cache {
    pub fn new(encoder: Encoder, max_age: Duration) -> Self {
        Cache { map: HashMap::new(), encoder, max_age }
    }

    pub fn get(&self, key: &TileKey) -> Option<&[u8]> {
        self.map.get(key).map(|e| e.bytes.as_slice())
    }

    pub fn insert(&mut self, key: TileKey, t: &Tile) {
        let bytes = self.encoder.encode(t);
        self.map.insert(key, Entry::new(bytes));
        evict(&mut self.map, self.max_age);
    }
}

/// Hash of a tile position, used as the cache key.
pub fn key_hash(x: u32, y: u32, zoom: u8) -> u64 {
    let mut h = (x as u64) << 32 | y as u64;
    h ^= (zoom as u64) << 56;
    h
}

pub fn evict(map: &mut Tiles, max_age: Duration) {
    let now = Instant::now();
    map.retain(|_, entry| {
        now - entry.last_used < max_age
    });
}
EOF

cat > src/eviction.rs <<'EOF'
use std::time::Duration;

use crate::cache::Tiles;

pub fn sweep(map: &mut Tiles, budget: usize) {
    if map.len() <= budget {
        return;
    }
    let mut keys: Vec<_> = map.keys().copied().collect();
    keys.sort();
    for k in keys.into_iter().skip(budget) {
        map.remove(&k);
    }
}
EOF

cat > src/config.rs <<'EOF'
use std::time::Duration;

pub struct Config {
    pub max_age: Duration,
    pub budget: usize,
}

impl Config {
    pub fn with_age(max_age: Duration, budget: usize) -> Self { Config { max_age, budget } }
}
EOF

cat > .gitlab-ci.yml <<'EOF'
test:
  image: rust:1.97
  script:
    - cargo test
EOF

g add . && g commit -qm "Tile cache"

g switch -q -c move-eviction

# Commit 1: move evict to eviction.rs, now on tokio's clock; insert takes a lock.
cat > src/cache.rs <<'EOF'
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use crate::encoder::Encoder;

pub type Tiles = HashMap<TileKey, Entry>;

pub struct Cache {
    map: Mutex<Tiles>,
    encoder: Encoder,
    max_age: Duration,
}

impl Cache {
    pub fn new(encoder: Encoder, max_age: Duration) -> Self {
        Cache { map: Mutex::new(HashMap::new()), encoder, max_age }
    }

    pub fn get(&self, key: &TileKey) -> Option<Vec<u8>> {
        self.map.lock().unwrap().get(key).map(|e| e.bytes.clone())
    }

    pub fn insert(&self, key: TileKey, t: &Tile) {
        let bytes = self.encoder.encode(t);
        let mut map = self.map.lock().unwrap();
        map.insert(key, Entry::new(bytes));
    }
}

/// Hash of a tile position, used as the cache key.
pub fn key_hash(x: u32, y: u32, zoom: u8) -> u64 {
    let mut h = (x as u64) << 32 | y as u64;
    h ^= (zoom as u64) << 56;
    h
}
EOF

cat > src/eviction.rs <<'EOF'
use std::time::Duration;

use tokio::time::Instant;

use crate::cache::Tiles;

pub fn sweep(map: &mut Tiles, budget: usize, max_age: Duration) {
    evict(map, max_age);
    if map.len() <= budget {
        return;
    }
    let mut keys: Vec<_> = map.iter().map(|(k, e)| (e.last_used, *k)).collect();
    keys.sort();
    for (_, k) in keys.into_iter().take(map.len() - budget) {
        map.remove(&k);
    }
}

pub fn evict(map: &mut Tiles, max_age: Duration) {
    let now = Instant::now();
    map.retain(|_, entry| {
        now - entry.last_used < max_age
    });
}
EOF
g commit -qam "Move tile eviction out of the request path"

# Commit 2: rename key_hash to tile_key, reformat with_age, CI tweak.
sed -e 's/^pub fn key_hash(x: u32, y: u32, zoom: u8) -> u64 {$/pub fn tile_key(x: u32, y: u32, zoom: u8) -> u64 {/' src/cache.rs > src/cache.rs.new
mv src/cache.rs.new src/cache.rs

cat > src/config.rs <<'EOF'
use std::time::Duration;

pub struct Config {
    pub max_age: Duration,
    pub budget: usize,
}

impl Config {
    pub fn with_age(
        max_age: Duration,
        budget: usize,
    ) -> Self {
        Config {
            max_age,
            budget,
        }
    }
}
EOF

cat > .gitlab-ci.yml <<'EOF'
test:
  image: rust:1.97
  script:
    - cargo test --all-features
EOF
g commit -qam "Rename key_hash to tile_key, format config"

echo "Demo repo ready in $(pwd). Try:"
echo "  sen --repo $(pwd) --range main...move-eviction"
