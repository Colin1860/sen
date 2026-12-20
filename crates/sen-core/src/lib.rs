//! Analysis core: model, accounting and checks. No I/O.

pub mod account;
pub mod linediff;
pub mod model;

pub use account::account;
pub use model::*;
