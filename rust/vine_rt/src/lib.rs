//! Native runtime for VineOS, in Rust.
//!
//! Built as a `staticlib` and linked into `libvine_runtime.so` by the
//! existing CMake build, so the JNI surface in `cpp/vine_runtime.cpp` stays
//! the single entry point and no Kotlin call site changes.
//!
//! Modules are ported one at a time. A module only lands here once it has a
//! test that runs on the host, because the Android build cannot be run from
//! the development device.

pub mod container;
pub mod utils;
