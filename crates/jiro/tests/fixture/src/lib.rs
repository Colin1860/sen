//! Functions with known effects, for jiro's tests. `#[inline(never)]` keeps each one a
//! function of its own, as most real functions are.

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

pub struct S {
    a: Mutex<u32>,
    b: Mutex<Vec<u8>>,
    r: RwLock<String>,
}

#[inline(never)]
pub fn plain(x: u32) -> u32 {
    x.wrapping_mul(3)
}

#[inline(never)]
pub fn takes_a(s: &S) -> u32 {
    *s.a.lock().unwrap() + 1
}

#[inline(never)]
pub fn tries(s: &S) -> Option<u32> {
    s.a.try_lock().ok().map(|g| *g)
}

#[inline(never)]
pub fn reads(s: &S) -> usize {
    s.r.read().unwrap().len()
}

#[inline(never)]
pub fn alloc_under_lock(s: &S, x: u8) {
    let mut g = s.b.lock().unwrap();
    g.push(x);
}

#[inline(never)]
pub fn a_then_b(s: &S) {
    let _a = s.a.lock().unwrap();
    let mut b = s.b.lock().unwrap();
    b.clear();
}

#[inline(never)]
pub fn b_then_a(s: &S) {
    let _b = s.b.lock().unwrap();
    let mut a = s.a.lock().unwrap();
    *a += 1;
}

#[inline(never)]
pub fn via_callee(s: &S) -> u32 {
    takes_a(s).wrapping_mul(2)
}

#[inline(never)]
pub fn index(v: &[u32], i: usize) -> u32 {
    v[i]
}

#[inline(never)]
pub fn masked_index(v: &[u32; 4], i: usize) -> u32 {
    v[i & 3]
}

#[inline(never)]
pub fn sleeps() {
    std::thread::sleep(std::time::Duration::from_millis(1));
}

#[inline(never)]
pub fn reads_file() -> std::io::Result<String> {
    std::fs::read_to_string("/nonexistent")
}

#[inline(never)]
pub fn map_insert(m: &mut HashMap<u32, u32>, k: u32) {
    m.insert(k, 1);
}

#[inline(never)]
pub fn dropped_early(s: &S) -> u32 {
    let g = s.a.lock().unwrap();
    let v = *g;
    drop(g);
    sleeps();
    plain(v)
}

#[inline(never)]
pub fn dynamic(f: &dyn Fn() -> u32) -> u32 {
    f()
}

#[inline(never)]
pub fn env() -> Option<String> {
    std::env::var("HOME").ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn t() {
        assert_eq!(super::plain(1), 3);
    }
}
