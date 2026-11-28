//! Opt-in profiling counters (benchmark-only instrumentation).
//!
//! Compiled to no-ops unless the `prof` cargo feature is enabled. Counters are
//! thread-local, so parallel environments on different threads do not interfere.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Phase {
    Prologue = 0,
    Commands,
    Spatial,
    Production,
    Entities,
    Projectiles,
    Prune,
    Pop,
    Fog,
    Winner,
}

pub const PHASE_NAMES: [&str; 10] = [
    "prologue", "commands", "spatial", "production", "entities", "projectiles", "prune", "pop",
    "fog", "winner",
];

#[derive(Debug, Clone, Default)]
pub struct Counters {
    pub phase_ns: [u64; 10],
    pub path_calls: u64,
    pub path_ns: u64,
    pub path_expanded: u64,
    pub path_empty: u64,
    pub query_calls: u64,
    pub query_candidates: u64,
    pub linear_scans: u64,
}

#[cfg(feature = "prof")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use std::time::Instant;

    thread_local! {
        static C: RefCell<Counters> = RefCell::new(Counters::default());
    }

    pub fn snapshot() -> Counters {
        C.with(|c| c.borrow().clone())
    }
    pub fn reset() {
        C.with(|c| *c.borrow_mut() = Counters::default());
    }
    pub fn with(f: impl FnOnce(&mut Counters)) {
        C.with(|c| f(&mut c.borrow_mut()));
    }

    pub struct PhaseTimer(Phase, Instant);
    impl PhaseTimer {
        #[inline]
        pub fn new(p: Phase) -> Self {
            Self(p, Instant::now())
        }
    }
    impl Drop for PhaseTimer {
        fn drop(&mut self) {
            let ns = self.1.elapsed().as_nanos() as u64;
            let p = self.0 as usize;
            with(|c| c.phase_ns[p] += ns);
        }
    }

    pub struct PathTimer(Instant);
    impl PathTimer {
        #[inline]
        pub fn new() -> Self {
            Self(Instant::now())
        }
    }
    impl Drop for PathTimer {
        fn drop(&mut self) {
            let ns = self.0.elapsed().as_nanos() as u64;
            with(|c| {
                c.path_calls += 1;
                c.path_ns += ns;
            });
        }
    }
}

#[cfg(not(feature = "prof"))]
mod imp {
    use super::*;
    pub fn snapshot() -> Counters {
        Counters::default()
    }
    pub fn reset() {}
    #[inline(always)]
    pub fn with(_f: impl FnOnce(&mut Counters)) {}
    pub struct PhaseTimer;
    impl PhaseTimer {
        #[inline(always)]
        pub fn new(_p: Phase) -> Self {
            Self
        }
    }
    pub struct PathTimer;
    impl PathTimer {
        #[inline(always)]
        pub fn new() -> Self {
            Self
        }
    }
}

pub use imp::{PathTimer, PhaseTimer, reset, snapshot, with};

pub const ENABLED: bool = cfg!(feature = "prof");
