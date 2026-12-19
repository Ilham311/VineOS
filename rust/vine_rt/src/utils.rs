//! Port of `app/src/main/cpp/utils/vine_utils.cpp`.
//!
//! Scaffold stage: the pure-logic helpers are ported and tested here. The
//! syscall layer (`mkdir`, `fork`/`exec`, signals) and the Android property
//! reads (`__system_property_get`) arrive with the `libc` dependency in the
//! next port, not in this commit.

use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

/// Creates `path` and every missing parent, treating an existing directory as
/// success. The mode bits match the C++ `mkdirs()` default.
pub fn create_dirs(path: &str, mode: u32) -> Result<(), std::io::Error> {
    if path.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "empty path",
        ));
    }

    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(mode);
    match builder.create(path) {
        Ok(()) => Ok(()),
        // mkdirs() in the C++ version treats an existing directory as success.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

pub fn path_exists(path: &str) -> bool {
    Path::new(path).exists()
}

pub fn is_directory(path: &str) -> bool {
    Path::new(path).is_dir()
}

pub fn read_file(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

pub fn write_file(path: &str, contents: &str) -> bool {
    std::fs::write(path, contents).is_ok()
}

pub fn file_size(path: &str) -> i64 {
    match std::fs::metadata(path) {
        Ok(m) => m.len() as i64,
        Err(_) => -1,
    }
}

/// Parses the AArch32 probe inputs into a single answer.
///
/// The C++ version reads four sources in order and stops at the first that
/// says "supported". This pure function takes the same four inputs and
/// applies the same order, so the probe itself stays a thin syscall layer
/// that is easy to fake in tests.
pub struct AArch32Probe {
    pub abilist32: Option<String>,
    pub abilist: Option<String>,
    pub abi_knob_exists: bool,
    pub cpuinfo: Option<String>,
}

pub fn host_supports_aarch32(p: &AArch32Probe) -> bool {
    if p.abilist32.as_deref().is_some_and(|s| !s.is_empty()) {
        return true;
    }
    if p.abilist.as_deref().is_some_and(|s| s.contains("armeabi")) {
        return true;
    }
    if p.abi_knob_exists {
        return true;
    }
    if p.cpuinfo
        .as_deref()
        .is_some_and(|s| s.contains("aarch32_el0"))
    {
        return true;
    }
    false
}

/// Splits a comma-separated ABI list, dropping empty entries the way the C++
/// `host_abi_list()` does.
pub fn split_abi_list(list: &str) -> Vec<String> {
    list.split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abilist32_wins() {
        let p = AArch32Probe {
            abilist32: Some("armeabi-v7a,armeabi".into()),
            abilist: None,
            abi_knob_exists: false,
            cpuinfo: None,
        };
        assert!(host_supports_aarch32(&p));
    }

    #[test]
    fn abilist_checks_for_armeabi() {
        let p = AArch32Probe {
            abilist32: Some(String::new()),
            abilist: Some("arm64-v8a,armeabi-v7a,armeabi".into()),
            abi_knob_exists: false,
            cpuinfo: None,
        };
        assert!(host_supports_aarch32(&p));
    }

    #[test]
    fn arm64_only_is_negative() {
        let p = AArch32Probe {
            abilist32: Some(String::new()),
            abilist: Some("arm64-v8a".into()),
            abi_knob_exists: false,
            cpuinfo: Some("processor\t: 0\nARMv8 Processor rev 1".into()),
        };
        assert!(!host_supports_aarch32(&p));
    }

    #[test]
    fn cpuinfo_flag_is_the_last_layer() {
        let p = AArch32Probe {
            abilist32: None,
            abilist: None,
            abi_knob_exists: false,
            cpuinfo: Some("Features : fp asimd aarch32_el0".into()),
        };
        assert!(host_supports_aarch32(&p));
    }

    #[test]
    fn abi_list_splits_and_drops_empty() {
        assert_eq!(
            split_abi_list("arm64-v8a,armeabi-v7a,"),
            vec!["arm64-v8a", "armeabi-v7a"]
        );
        assert!(split_abi_list("").is_empty());
    }

    #[test]
    fn dirs_are_idempotent() {
        let base = std::env::temp_dir().join(format!("vine_rt_test_{}", std::process::id()));
        let sub = base.join("a/b/c");
        let s = sub.to_str().unwrap();
        assert!(create_dirs(s, 0o755).is_ok());
        assert!(create_dirs(s, 0o755).is_ok());
        assert!(is_directory(s));
        let _ = std::fs::remove_dir_all(&base);
    }
}
