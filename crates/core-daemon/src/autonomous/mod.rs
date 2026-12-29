//! Core-owned autonomous fixture orchestration. Interface-only evidence is a
//! scoped result until the complete supported diagnostic plan is measured.

pub mod native_fixture;
pub mod route_fixture;

pub mod coordinator;

pub(crate) mod android_worker;

pub mod kernel_worker;

mod framework_fixture;

mod environment;
mod framework_run;
mod ports_fixture;
mod process;

use crate::boot_time;
