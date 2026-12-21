//! What a function is, by its demangled name: a lock, a wait, a system call, a panic or an
//! allocation; something that does none of those; or something to look inside.
//!
//! Precompiled code (std's non-generic functions, C libraries) cannot be looked inside, so
//! a call there that is not on these lists is `Unknown`, never "none".

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Effect {
    /// Takes a lock. `of`: the protected type, when the name says it.
    Lock {
        primitive: String,
        of: Option<String>,
        blocking: bool,
    },
    /// Waits for something else: a condition variable, a channel, a thread, a one-time init.
    Wait {
        what: String,
    },
    Syscall {
        what: String,
    },
    Panic {
        cause: PanicCause,
    },
    Alloc {
        what: String,
    },
    /// Cannot tell what happens there.
    Unknown {
        why: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PanicCause {
    /// Index or slice out of bounds.
    Bounds,
    /// `unwrap` or `expect` on `None` or `Err`.
    Unwrap,
    /// `lock().unwrap()`: only if another thread panicked while holding the lock.
    Poisoned,
    /// Division by zero, or overflow where overflow checks are on.
    Arithmetic,
    /// `panic!`, `unreachable!`, `assert!` and friends.
    Explicit,
}

/// How to treat a function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Class {
    /// It is the effect; its insides do not matter.
    Effects(Vec<Effect>),
    /// No effect worth reporting; do not look inside.
    Clean,
    /// Look at what it does.
    Follow,
}

/// A symbol, demangled without hashes: `<std::sync::poison::mutex::Mutex<u32>>::lock`.
pub fn demangle(symbol: &str) -> String {
    format!("{:#}", rustc_demangle::demangle(symbol))
}

/// A function compiled in this module, or inlined into it.
pub fn class_of_function(name: &str) -> Class {
    if let Some(e) = lock(name).or_else(|| wait(name)) {
        return Class::Effects(vec![e]);
    }
    if let Some(c) = precompiled(name) {
        // The same names also appear compiled in (generic or inlined std code).
        if c != Class::Follow {
            return c;
        }
    }
    Class::Follow
}

/// A function that is only declared: compiled elsewhere.
pub fn class_of_external(name: &str) -> Class {
    if let Some(e) = lock(name).or_else(|| wait(name)) {
        return Class::Effects(vec![e]);
    }
    match precompiled(name) {
        Some(Class::Follow) | None => {
            Class::Effects(vec![Effect::Unknown { why: format!("calls precompiled {}", short(name)) }])
        }
        Some(c) => c,
    }
}

/// The last segments of a long name, for messages.
pub fn short(name: &str) -> String {
    let n = name.len();
    if n <= 90 { name.to_owned() } else { format!("…{}", &name[n - 88..]) }
}

/// The text between the first `<` and its matching `>`.
fn generic_args(s: &str) -> Option<&str> {
    let open = s.find('<')?;
    let mut depth = 0;
    for (i, c) in s[open..].char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[open + 1..open + i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits generic arguments at top-level commas.
fn split_args(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, c) in s.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

/// `<TYPE>::method` (or `<TYPE as Trait>::method`): the type and the method.
fn method_of(name: &str) -> Option<(&str, &str)> {
    let inner = name.strip_prefix('<')?;
    let close = {
        let mut depth = 1;
        let mut end = None;
        for (i, c) in inner.char_indices() {
            match c {
                '<' => depth += 1,
                '>' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        end?
    };
    let ty = &inner[..close];
    let method = inner[close + 1..].strip_prefix("::")?;
    Some((ty.split(" as ").next().unwrap_or(ty), method))
}

/// The last path segment of a type, without its generic arguments: `Mutex`.
fn type_name(ty: &str) -> &str {
    let base = ty.split('<').next().unwrap_or(ty);
    base.rsplit("::").next().unwrap_or(base)
}

fn lock(name: &str) -> Option<Effect> {
    if name == "pthread_mutex_lock" || name == "pthread_rwlock_rdlock" || name == "pthread_rwlock_wrlock" {
        return Some(Effect::Lock { primitive: name.into(), of: None, blocking: true });
    }
    let (ty, method) = method_of(name)?;
    let method = method.split("::").next().unwrap_or(method);
    let args = generic_args(ty).map(split_args).unwrap_or_default();
    let tn = type_name(ty);
    let of = if ty.starts_with("lock_api::") {
        // lock_api::Mutex<RawMutex, T>
        args.get(1)
    } else if ["std::sync::", "tokio::sync::", "async_lock::", "futures_util::lock::", "spin::"]
        .iter()
        .any(|p| ty.starts_with(p))
    {
        args.first()
    } else {
        return None;
    }
    .map(|s| s.to_string());
    let kind = match (tn, method) {
        ("Mutex" | "ReentrantMutex" | "FairMutex", "lock") => Some(("Mutex", true)),
        ("Mutex" | "ReentrantMutex" | "FairMutex", "try_lock") => Some(("Mutex", false)),
        ("RwLock", "read" | "upgradable_read") => Some(("RwLock read", true)),
        ("RwLock", "write") => Some(("RwLock write", true)),
        ("RwLock", "try_read" | "try_upgradable_read") => Some(("RwLock read", false)),
        ("RwLock", "try_write") => Some(("RwLock write", false)),
        _ => None,
    }?;
    let crate_name = ty.split("::").next().unwrap_or("");
    let primitive = match crate_name {
        "std" => kind.0.to_owned(),
        "lock_api" => format!("parking_lot {}", kind.0),
        "tokio" => format!("tokio {} (async)", kind.0),
        other => format!("{other} {}", kind.0),
    };
    Some(Effect::Lock { primitive, of, blocking: kind.1 })
}

fn wait(name: &str) -> Option<Effect> {
    let what = if name.starts_with("pthread_cond_wait") || name.starts_with("pthread_cond_timedwait") {
        "condition variable"
    } else if name == "pthread_join" {
        "joins a thread"
    } else if let Some((ty, method)) = method_of(name) {
        let method = method.split("::").next().unwrap_or(method);
        match (type_name(ty), method) {
            ("Condvar", m) if m.starts_with("wait") && ty.starts_with("std::sync") => "condition variable",
            ("Receiver", "recv" | "recv_timeout" | "recv_deadline" | "iter") if ty.starts_with("std::sync::mpsc") => {
                "channel receive"
            }
            ("Sender" | "SyncSender", "send") if ty.starts_with("std::sync::mpsc") => {
                "channel send (may block when full)"
            }
            ("JoinHandle", "join") => "joins a thread",
            ("OnceLock", "get_or_init" | "initialize" | "get_or_try_init" | "wait") => "one-time initialisation",
            ("LazyLock", "force" | "deref") => "one-time initialisation",
            ("Once", m) if m.starts_with("call") || m == "wait" => "one-time initialisation",
            ("Barrier", "wait") => "barrier",
            _ => return None,
        }
    } else if name.starts_with("std::thread::park") || name.starts_with("std::thread::functions::park") {
        "parks the thread"
    } else if name.starts_with("std::sys::sync::once::") && name.contains("::call") {
        "one-time initialisation"
    } else {
        return None;
    };
    Some(Effect::Wait { what: what.into() })
}

const LIBC_IO: &[&str] = &[
    "read",
    "write",
    "pread",
    "pwrite",
    "readv",
    "writev",
    "open",
    "openat",
    "close",
    "fsync",
    "fdatasync",
    "lseek",
    "stat",
    "fstat",
    "lstat",
    "poll",
    "select",
    "epoll_wait",
    "epoll_ctl",
    "kevent",
    "kqueue",
    "recv",
    "recvfrom",
    "recvmsg",
    "send",
    "sendto",
    "sendmsg",
    "accept",
    "accept4",
    "connect",
    "bind",
    "listen",
    "socket",
    "ioctl",
    "fcntl",
    "mmap",
    "munmap",
    "mprotect",
    "madvise",
    "futex",
    "syscall",
    "getrandom",
    "getentropy",
];
const LIBC_SLEEP: &[&str] = &["nanosleep", "usleep", "sleep", "clock_nanosleep"];
const LIBC_CLOCK: &[&str] = &["clock_gettime", "gettimeofday", "mach_absolute_time", "mach_continuous_time"];
const LIBC_ALLOC: &[&str] = &["malloc", "calloc", "realloc", "posix_memalign", "aligned_alloc", "memalign", "valloc"];
const CLEAN_EXACT: &[&str] = &[
    "memcpy",
    "memmove",
    "memset",
    "memcmp",
    "bcmp",
    "strlen",
    "free",
    "__rust_dealloc",
    "__rustc::__rust_dealloc",
    "__rust_no_alloc_shim_is_unstable",
    "__rust_no_alloc_shim_is_unstable_v2",
    "__rustc::__rust_no_alloc_shim_is_unstable",
    "__rustc::__rust_no_alloc_shim_is_unstable_v2",
    "rust_eh_personality",
    "std::panicking::panic_count::is_zero_slow_path",
    "pthread_mutex_unlock",
    "pthread_rwlock_unlock",
    "pthread_cond_signal",
    "pthread_cond_broadcast",
    "abort",
];

/// Known precompiled functions. `Some(Follow)` for names to look inside when compiled in.
fn precompiled(name: &str) -> Option<Class> {
    let e = |e: Effect| Some(Class::Effects(vec![e]));
    let sys = |what: &str| e(Effect::Syscall { what: what.into() });
    let panic = |cause| e(Effect::Panic { cause });

    if name.starts_with("llvm.") || CLEAN_EXACT.contains(&name) {
        return Some(Class::Clean);
    }
    // The allocator itself; `__rustc::` is how recent compilers name it.
    let bare = name.strip_prefix("__rustc::").unwrap_or(name);
    if matches!(bare, "__rust_alloc" | "__rust_alloc_zeroed" | "__rust_realloc") {
        let what = match bare {
            "__rust_alloc_zeroed" => "heap memory, zeroed",
            "__rust_realloc" => "grows or shrinks heap memory",
            _ => "heap memory",
        };
        return e(Effect::Alloc { what: what.into() });
    }
    if LIBC_ALLOC.contains(&name) {
        return e(Effect::Alloc { what: format!("heap memory ({name})") });
    }
    if LIBC_SLEEP.contains(&name) {
        return sys("sleep");
    }
    if LIBC_CLOCK.contains(&name) {
        return sys("clock");
    }
    if LIBC_IO.contains(&name) {
        return sys(name);
    }
    // Panics.
    if name.starts_with("core::panicking::panic_in_cleanup")
        || name.starts_with("core::panicking::panic_cannot_unwind")
        || name.starts_with("core::panicking::panic_nounwind")
        || name.starts_with("alloc::alloc::handle_alloc_error")
        || name.starts_with("alloc::raw_vec::handle_error")
        || name.starts_with("alloc::raw_vec::capacity_overflow")
        || name.starts_with("std::process::abort")
        || name.starts_with("<hashbrown::raw::Fallibility>::")
    {
        // Only when unwinding fails or memory runs out; not worth a line each.
        return Some(Class::Clean);
    }
    if name.starts_with("core::panicking::panic_bounds_check")
        || name.starts_with("core::slice::index::slice_")
        || name.starts_with("core::str::slice_error_fail")
        || name.starts_with("core::slice::index::slice_index_fail")
    {
        return panic(PanicCause::Bounds);
    }
    if name.starts_with("core::result::unwrap_failed")
        || name.starts_with("core::option::unwrap_failed")
        || name.starts_with("core::option::expect_failed")
    {
        return panic(PanicCause::Unwrap);
    }
    if name.starts_with("core::panicking::panic_const::") {
        return panic(PanicCause::Arithmetic);
    }
    if name.starts_with("core::panicking::")
        || name.starts_with("std::panicking::begin_panic")
        || name.starts_with("std::panicking::panic_fmt")
        || name.starts_with("std::rt::begin_panic")
    {
        return panic(PanicCause::Explicit);
    }
    // System calls through std.
    let std_sys: &[(&str, &str)] = &[
        ("std::thread::functions::sleep", "sleep"),
        ("std::thread::sleep", "sleep"),
        ("std::fs::", "file I/O"),
        ("<std::fs::", "file I/O"),
        ("std::net::", "network"),
        ("<std::net::", "network"),
        ("std::io::stdio::", "stdout or stderr"),
        ("<std::io::stdio::", "stdout or stderr"),
        ("std::process::", "process"),
        ("<std::process::", "process"),
        ("std::time::Instant::now", "clock"),
        ("<std::time::Instant>::now", "clock"),
        ("<std::time::SystemTime>::now", "clock"),
        ("std::sys::pal::unix::time::", "clock"),
        ("std::thread::spawn", "spawns a thread"),
        ("<std::thread::Builder>::spawn", "spawns a thread"),
        ("std::thread::lifecycle::spawn", "spawns a thread"),
        ("std::sys::fs::", "file I/O"),
        ("std::sys::net::", "network"),
        ("std::os::", "operating system"),
    ];
    for (prefix, what) in std_sys {
        if name.starts_with(prefix) {
            return sys(what);
        }
    }
    if name.starts_with("std::env::var") || name.starts_with("std::env::_var") || name.starts_with("std::env::vars") {
        // Reads the environment under std's environment lock, into a new String.
        return Some(Class::Effects(vec![
            Effect::Lock { primitive: "std environment lock".into(), of: None, blocking: true },
            Effect::Alloc { what: "String".into() },
        ]));
    }
    // Growing a Vec or String: std ships some of these precompiled (`RawVec<u8>`).
    if (name.starts_with("<alloc::raw_vec::RawVec") || name.starts_with("alloc::raw_vec::"))
        && name.contains("deallocate")
    {
        return Some(Class::Clean);
    }
    if (name.starts_with("<alloc::raw_vec::RawVec") || name.starts_with("alloc::raw_vec::"))
        && ["grow", "reserve", "allocate", "with_capacity", "try_reserve", "shrink"].iter().any(|w| name.contains(w))
    {
        return e(Effect::Alloc { what: "grows a buffer".into() });
    }
    // std's precompiled owned copies: a String, a Vec<u8> or a boxed str.
    if (name.starts_with("<alloc::") && name.ends_with("Clone>::clone"))
        || name.starts_with("<str as alloc::string::ToString>::to_string")
        || name.starts_with("alloc::str::<impl str>::to_")
        || name.starts_with("<alloc::string::String>::from_utf8_lossy")
        || name.starts_with("alloc::slice::<impl [")
    {
        return e(Effect::Alloc { what: "copies into a new buffer".into() });
    }
    if name.starts_with("alloc::fmt::format::format_inner") || name.starts_with("alloc::fmt::format") {
        return e(Effect::Alloc { what: "format!".into() });
    }
    // std's own lock and unlock below `Mutex<T>::lock`: reached only through it.
    // On Linux, unlocking wakes waiters through a futex.
    let wakes = name.ends_with(">::wake") || name.ends_with(">::wake_writer_or_readers") || name.contains("futex_wake");
    if (name.starts_with("<std::sys::") || name.starts_with("std::sys::"))
        && (name.ends_with(">::unlock") || name.contains("unlock_contended") || wakes)
    {
        return Some(Class::Clean);
    }
    if (name.starts_with("<std::sys::sync::") || name.starts_with("<std::sys::pal::unix::sync::"))
        && (name.contains("::lock") || name.contains("::read") || name.contains("::write"))
    {
        return e(Effect::Lock { primitive: "std lock (internal)".into(), of: None, blocking: true });
    }
    None
}

/// Whether a call through a pointer made inside the function `owner` is known: hashbrown
/// passes its hasher and drop functions as pointers, to compile its table code once.
pub fn known_indirect(owner: &str) -> bool {
    owner.starts_with("<hashbrown::raw::") || owner.starts_with("hashbrown::raw::")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock(primitive: &str, of: Option<&str>, blocking: bool) -> Class {
        Class::Effects(vec![Effect::Lock { primitive: primitive.into(), of: of.map(Into::into), blocking }])
    }

    #[test]
    fn locks_by_name() {
        assert_eq!(class_of_function("<std::sync::poison::mutex::Mutex<u32>>::lock"), lock("Mutex", Some("u32"), true));
        assert_eq!(
            class_of_function("<std::sync::poison::mutex::Mutex<alloc::vec::Vec<u8>>>::try_lock"),
            lock("Mutex", Some("alloc::vec::Vec<u8>"), false)
        );
        assert_eq!(
            class_of_function("<std::sync::poison::rwlock::RwLock<alloc::string::String>>::read"),
            lock("RwLock read", Some("alloc::string::String"), true)
        );
        assert_eq!(
            class_of_function("<lock_api::mutex::Mutex<parking_lot::raw_mutex::RawMutex, u64>>::lock"),
            lock("parking_lot Mutex", Some("u64"), true)
        );
        assert_eq!(
            class_of_function("<tokio::sync::mutex::Mutex<u8>>::lock::{closure#0}"),
            lock("tokio Mutex (async)", Some("u8"), true)
        );
        assert_eq!(class_of_function("<std::sync::poison::mutex::Mutex<u32>>::get_mut"), Class::Follow);
        assert_eq!(class_of_function("<my::Mutex<u32>>::lock"), Class::Follow);
    }

    #[test]
    fn precompiled_calls() {
        let class = |n| class_of_external(n);
        assert_eq!(
            class("std::thread::functions::sleep"),
            Class::Effects(vec![Effect::Syscall { what: "sleep".into() }])
        );
        assert_eq!(
            class("std::fs::read_to_string::inner"),
            Class::Effects(vec![Effect::Syscall { what: "file I/O".into() }])
        );
        assert_eq!(class("__rustc::__rust_alloc"), Class::Effects(vec![Effect::Alloc { what: "heap memory".into() }]));
        assert_eq!(
            class("__rust_realloc"),
            Class::Effects(vec![Effect::Alloc { what: "grows or shrinks heap memory".into() }])
        );
        assert_eq!(
            class("core::panicking::panic_bounds_check"),
            Class::Effects(vec![Effect::Panic { cause: PanicCause::Bounds }])
        );
        assert_eq!(
            class("core::result::unwrap_failed"),
            Class::Effects(vec![Effect::Panic { cause: PanicCause::Unwrap }])
        );
        assert_eq!(class("core::panicking::panic_in_cleanup"), Class::Clean);
        assert_eq!(class("<hashbrown::raw::Fallibility>::alloc_err"), Class::Clean);
        assert!(
            matches!(&class("<alloc::string::String as core::clone::Clone>::clone"), Class::Effects(a) if matches!(a[0], Effect::Alloc { .. }))
        );
        assert_eq!(class("<alloc::raw_vec::RawVecInner>::deallocate"), Class::Clean);
        assert!(
            matches!(&class("<alloc::raw_vec::RawVecInner>::grow_amortized"), Class::Effects(u) if matches!(u[0], Effect::Alloc { .. }))
        );
        assert_eq!(class("llvm.memcpy.p0.p0.i64"), Class::Clean);
        let Class::Effects(env) = class("std::env::_var") else { panic!() };
        assert_eq!(env.len(), 2);
        let Class::Effects(u) = class("core::fmt::write") else { panic!() };
        assert!(matches!(&u[0], Effect::Unknown { .. }));
        assert_eq!(class("<std::sys::pal::unix::sync::mutex::Mutex>::unlock"), Class::Clean);
        assert_eq!(class("<std::sys::sync::mutex::futex::Mutex>::wake"), Class::Clean, "Linux unlock");
    }

    #[test]
    fn waits() {
        let w = |what: &str| Class::Effects(vec![Effect::Wait { what: what.into() }]);
        assert_eq!(class_of_function("<std::sync::mpsc::Receiver<u32>>::recv"), w("channel receive"));
        assert_eq!(class_of_function("<std::sync::poison::condvar::Condvar>::wait::<u32>"), w("condition variable"));
        assert_eq!(
            class_of_function("<std::sync::once_lock::OnceLock<u8>>::initialize::<_>"),
            w("one-time initialisation")
        );
        assert_eq!(class_of_function("<std::thread::JoinHandle<()>>::join"), w("joins a thread"));
    }
}
