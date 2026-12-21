//! Analysis core: model, accounting and checks. No I/O.

pub mod account;
pub mod check;
pub mod linediff;
pub mod model;
pub mod nav;
pub mod testcode;

pub use account::account;
pub use model::*;
