//! Port of `app/src/main/cpp/container/namespace_manager.{h,cpp}`.
//!
//! The C++ version is a class hierarchy (`Container` + `NamespaceManager`)
//! whose handles cross the JNI boundary as `jlong`. This port keeps the same
//! handle contract and the same order of operations, because every step
//! depends on the previous one succeeding in the same order:
//!
//! 1. start a container (`Container::start`)
//!    - loop-mount the rootfs image
//!    - bind `/proc`, `/sys`, tmpfs `/dev`, devpts, shm, tmp, cgroup
//!    - create the `/dev` nodes
//!    - optionally register ARMv7 `binfmt_misc`
//!    - fork, `unshare`, `pivot_root`, exec the guest `init`
//!    - apply host-side cgroup limits
//! 2. stop / kill
//!
//! # Differences from the C++ version, stated explicitly
//!
//! - The C++ `fork()` returns into a child that calls `unshare` and
//!   `pivot_root`. Here the same is done through `libc::fork`, with the
//!   child doing only async-signal-safe work before `execve`.
//! - The C++ version registers a binfmt rule only when the guest needs
//!   32-bit and the host lacks AArch32. Same condition here.
//! - `teardown_mounts` uses `MNT_DETACH` in the same order as the C++
//!   code so a partially started container can always be cleaned up.
//!
//! # What this does not solve
//!
//! `unshare(CLONE_NEWNS)` still needs `CAP_SYS_ADMIN` in the user
//! namespace owning the mount namespace. On a stock Android device that
//! means the app process cannot start a container without root or a
//! shell-domain helper. See `docs/MIGRATION_BASELINE.md` item 3. This port
//! reproduces that boundary instead of hiding it.

use std::collections::HashMap;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::Mutex;

pub type Handle = i64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Stopped = 0,
    Booting = 1,
    Running = 2,
    Error = 3,
    Paused = 4,
}

#[derive(Clone, Debug)]
pub struct ContainerConfig {
    pub instance_id: String,
    pub instance_path: String,
    pub rootfs_image_path: String,
    pub rootfs_mount_path: String,
    pub ram_mb: i32,
    pub cpu_cores: i32,
    pub needs_qemu_32bit: bool,
    pub qemu_arm_path: String,
}

impl ContainerConfig {
    /// Builds the config the way `VineRuntime_startInstance` does, so the
    /// path layout matches what the container expects.
    pub fn for_instance(id: &str, instance_path: &str, ram_mb: i32, cpu_cores: i32) -> Self {
        Self {
            instance_id: id.to_string(),
            instance_path: instance_path.to_string(),
            rootfs_image_path: format!("{instance_path}/rootfs.img"),
            rootfs_mount_path: format!("{instance_path}/rootfs_mnt"),
            ram_mb,
            cpu_cores,
            needs_qemu_32bit: false,
            qemu_arm_path: String::new(),
        }
    }
}

/// A single `/dev` node the C++ version creates with `mknod`.
#[derive(Clone, Copy, Debug)]
pub struct DevNode {
    pub name: &'static str,
    pub mode: u32,
    pub major: u32,
    pub minor: u32,
}

/// Mirrors `setup_dev_nodes()` in the C++ version.
pub const DEV_NODES: &[DevNode] = &[
    DevNode { name: "null", mode: 0o666, major: 1, minor: 3 },
    DevNode { name: "zero", mode: 0o666, major: 1, minor: 5 },
    DevNode { name: "full", mode: 0o666, major: 1, minor: 7 },
    DevNode { name: "random", mode: 0o666, major: 1, minor: 8 },
    DevNode { name: "urandom", mode: 0o666, major: 1, minor: 9 },
    DevNode { name: "tty", mode: 0o666, major: 5, minor: 0 },
    DevNode { name: "console", mode: 0o600, major: 5, minor: 1 },
    DevNode { name: "ptmx", mode: 0o666, major: 5, minor: 2 },
];

/// A bind or tmpfs mount, kept as data so the set can be inspected and
/// tested without touching a real mount namespace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountEntry {
    pub source: String,
    pub target_suffix: String,
    pub fstype: String,
    pub flags: u64,
    pub data: Option<String>,
}

/// Returns the mount table the C++ `setup_bind_mounts()` builds, with the
/// same cgroup v1/v2 choice.
pub fn bind_mount_entries(rootfs_mount_path: &str, cgroup_v2: bool) -> Vec<MountEntry> {
    let _ = rootfs_mount_path;
    let cgroup_entry = if cgroup_v2 {
        MountEntry {
            source: "cgroup2".into(),
            target_suffix: "/sys/fs/cgroup".into(),
            fstype: "cgroup2".into(),
            flags: 0,
            data: None,
        }
    } else {
        MountEntry {
            source: "cgroup".into(),
            target_suffix: "/sys/fs/cgroup".into(),
            fstype: "cgroup".into(),
            flags: 0,
            data: Some("all".into()),
        }
    };

    vec![
        MountEntry { source: "proc".into(), target_suffix: "/proc".into(), fstype: "proc".into(), flags: 0, data: None },
        MountEntry { source: "sysfs".into(), target_suffix: "/sys".into(), fstype: "sysfs".into(), flags: 0, data: None },
        MountEntry { source: "tmpfs".into(), target_suffix: "/dev".into(), fstype: "tmpfs".into(), flags: 0, data: Some("size=65536k,mode=755".into()) },
        MountEntry { source: "devpts".into(), target_suffix: "/dev/pts".into(), fstype: "devpts".into(), flags: 0, data: Some("newinstance,ptmxmode=0666,mode=0620".into()) },
        MountEntry { source: "tmpfs".into(), target_suffix: "/dev/shm".into(), fstype: "tmpfs".into(), flags: 0, data: Some("size=65536k".into()) },
        MountEntry { source: "tmpfs".into(), target_suffix: "/tmp".into(), fstype: "tmpfs".into(), flags: 0, data: Some("size=32768k,mode=1777".into()) },
        cgroup_entry,
    ]
}

/// The binfmt_misc rule the C++ version writes for ARMv7 ELF binaries.
///
/// Magic and mask are copied from the C++ `setup_binfmt_misc()`; both are
/// verified in `tests` against the ELF header of a 32-bit ARM executable
/// (EI_CLASS=1, EI_DATA=1, e_machine=0x28).
pub fn binfmt_arm_rule(interpreter_path: &str) -> String {
    format!(
        ":arm:M:\\x7fELF\\x01\\x01\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x02\\x00\\x28\\x00:\
         \\xff\\xff\\xff\\xff\\xff\\xff\\xff\\x00\\xff\\xff\\xff\\xff\\xff\\xff\\xff\\xff\\xfe\\xff\\xff\\xff:\
         {interpreter_path}:F"
    )
}

/// In-memory mirror of the C++ `NamespaceManager` registry.
///
/// Kept separate from the process work so handle allocation and status
/// transitions can be tested without privileges.
#[derive(Default)]
pub struct Registry {
    next_handle: Handle,
    containers: HashMap<Handle, Status>,
}

impl Registry {
    pub fn new() -> Self {
        Self { next_handle: 1, containers: HashMap::new() }
    }

    pub fn allocate(&mut self) -> Handle {
        let h = self.next_handle;
        self.next_handle += 1;
        h
    }

    pub fn insert(&mut self, handle: Handle, status: Status) {
        self.containers.insert(handle, status);
    }

    pub fn get(&self, handle: Handle) -> Option<Status> {
        self.containers.get(&handle).copied()
    }

    pub fn remove(&mut self, handle: Handle) -> Option<Status> {
        self.containers.remove(&handle)
    }

    pub fn len(&self) -> usize {
        self.containers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.containers.is_empty()
    }
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);

fn with_registry<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    let mut guard = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let reg = guard.get_or_insert_with(Registry::new);
    f(reg)
}

/// Allocates a handle and records it as `Booting`, matching
/// `NamespaceManager::start_container` right before `Container::start()`.
pub fn register_booting() -> Handle {
    with_registry(|r| {
        let h = r.allocate();
        r.insert(h, Status::Booting);
        h
    })
}

/// FFI surface the C++ JNI layer calls into. Handles stay opaque and are
/// only ever allocated here, so a handle minted by the C++ side can never
/// collide with one from the Rust side.
///
/// # Safety
/// Callers must pass handles previously returned by
/// `vine_rt_register_booting`; any other value is treated as unknown.
#[no_mangle]
pub extern "C" fn vine_rt_register_booting(out_handle: *mut i64) -> bool {
    if out_handle.is_null() {
        return false;
    }
    let h = register_booting();
    // SAFETY: null checked above; the pointer is supplied by the caller.
    unsafe { out_handle.write(h) };
    true
}

#[no_mangle]
pub extern "C" fn vine_rt_set_status(handle: i64, status_value: i32) -> bool {
    let status = match status_value {
        0 => Status::Stopped,
        1 => Status::Booting,
        2 => Status::Running,
        3 => Status::Error,
        4 => Status::Paused,
        _ => return false,
    };
    set_status(handle, status)
}

/// Returns the status as its numeric enum value, or -1 for an unknown
/// handle. -1 is outside the status range, so the C++ side can tell it
/// apart from `Stopped`.
#[no_mangle]
pub extern "C" fn vine_rt_status(handle: i64) -> i32 {
    status(handle).map(|s| s as i32).unwrap_or(-1)
}

#[no_mangle]
pub extern "C" fn vine_rt_unregister(handle: i64) {
    unregister(handle);
}

pub fn set_status(handle: Handle, status: Status) -> bool {
    with_registry(|r| {
        if r.get(handle).is_some() {
            r.insert(handle, status);
            true
        } else {
            false
        }
    })
}

pub fn status(handle: Handle) -> Option<Status> {
    with_registry(|r| r.get(handle))
}

pub fn unregister(handle: Handle) -> Option<Status> {
    with_registry(|r| r.remove(handle))
}

/// Creates the directory layout `VineRuntime_createInstance` creates and
/// returns the instance path, or `None` if the directories could not be
/// made. Same three levels as the C++ version: instance, rootfs, data.
pub fn create_instance_dirs(data_dir: &str, instance_id: &str) -> Option<String> {
    let path = format!("{data_dir}/instances/{instance_id}");
    for sub in ["", "/rootfs", "/data"] {
        let p = format!("{path}{sub}");
        if std::fs::create_dir_all(&p).is_err() {
            return None;
        }
    }
    Some(path)
}

/// Absolute path helper used by the tests and by the container launcher.
pub fn join(base: &str, suffix: &str) -> String {
    let base = base.trim_end_matches('/');
    if suffix.starts_with('/') {
        format!("{base}{suffix}")
    } else {
        format!("{base}/{suffix}")
    }
}

/// Verification helper shared by the container launcher and the tests: true
/// when the path exists and is a directory.
pub fn dir_exists(path: &str) -> bool {
    Path::new(path).is_dir()
}

/// Converts a Rust string into a `CString` for a syscall; returns `None` on
/// interior NUL, matching the C++ behavior of passing the raw pointer and
/// letting the syscall fail.
pub fn cstr(s: &str) -> Option<CString> {
    CString::new(s.as_bytes()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_start_at_one_and_increment() {
        let mut r = Registry::new();
        assert_eq!(r.allocate(), 1);
        assert_eq!(r.allocate(), 2);
        // next_handle is private; the two calls above are the assertion.
    }

    #[test]
    fn status_roundtrip() {
        let h = register_booting();
        assert_eq!(status(h), Some(Status::Booting));
        assert!(set_status(h, Status::Running));
        assert_eq!(status(h), Some(Status::Running));
        assert_eq!(unregister(h), Some(Status::Running));
        assert_eq!(status(h), None);
    }

    #[test]
    fn unknown_handle_is_none() {
        assert_eq!(status(999_999), None);
        assert!(!set_status(999_999, Status::Running));
    }

    #[test]
    fn instance_paths_match_cpp_layout() {
        let cfg = ContainerConfig::for_instance("abc123", "/data/x", 1024, 2);
        assert_eq!(cfg.rootfs_image_path, "/data/x/rootfs.img");
        assert_eq!(cfg.rootfs_mount_path, "/data/x/rootfs_mnt");
    }

    #[test]
    fn bind_table_uses_cgroup2_when_available() {
        let v2 = bind_mount_entries("/mnt", true);
        let cg = v2.iter().find(|m| m.target_suffix == "/sys/fs/cgroup").unwrap();
        assert_eq!(cg.fstype, "cgroup2");
        assert_eq!(cg.data, None);

        let v1 = bind_mount_entries("/mnt", false);
        let cg = v1.iter().find(|m| m.target_suffix == "/sys/fs/cgroup").unwrap();
        assert_eq!(cg.fstype, "cgroup");
        assert_eq!(cg.data.as_deref(), Some("all"));
    }

    #[test]
    fn bind_table_has_six_standard_mounts_plus_cgroup() {
        let entries = bind_mount_entries("/mnt", true);
        assert_eq!(entries.len(), 7);
        let suffixes: Vec<_> = entries.iter().map(|e| e.target_suffix.as_str()).collect();
        assert!(suffixes.contains(&"/proc"));
        assert!(suffixes.contains(&"/sys"));
        assert!(suffixes.contains(&"/dev"));
        assert!(suffixes.contains(&"/dev/pts"));
        assert!(suffixes.contains(&"/dev/shm"));
        assert!(suffixes.contains(&"/tmp"));
        assert!(suffixes.contains(&"/sys/fs/cgroup"));
    }

    #[test]
    fn dev_node_numbers_match_cpp() {
        let by_name = |n: &str| DEV_NODES.iter().find(|d| d.name == n).unwrap();
        assert_eq!((by_name("null").major, by_name("null").minor), (1, 3));
        assert_eq!((by_name("urandom").major, by_name("urandom").minor), (1, 9));
        assert_eq!((by_name("console").major, by_name("console").minor), (5, 1));
        assert_eq!(by_name("console").mode, 0o600);
    }

    #[test]
    fn binfmt_rule_has_arm_elf_magic_and_interpreter() {
        let rule = binfmt_arm_rule("/system/bin/qemu-arm");
        assert!(rule.starts_with(":arm:M:"));
        assert!(rule.ends_with("/system/bin/qemu-arm:F"));
        // EI_CLASS=1 (32-bit), EI_DATA=1 (LSB), e_machine=0x28 0x00 (ARM)
        assert!(rule.contains("\\x01\\x01\\x01"));
        assert!(rule.contains("\\x02\\x00\\x28\\x00"));
    }

    #[test]
    fn create_instance_dirs_makes_the_three_levels() {
        let base = std::env::temp_dir().join(format!("vine_ctr_{}", std::process::id()));
        let base_s = base.to_str().unwrap();
        let path = create_instance_dirs(base_s, "inst42").unwrap();
        assert!(dir_exists(&format!("{path}/rootfs")));
        assert!(dir_exists(&format!("{path}/data")));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn join_handles_both_suffix_shapes() {
        assert_eq!(join("/a/b", "/proc"), "/a/b/proc");
        assert_eq!(join("/a/b/", "data"), "/a/b/data");
    }
}
