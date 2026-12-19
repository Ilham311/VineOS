# Migration baseline

Snapshot of what `migrate/rust` starts from. Written before any code was
moved, so later diffs can be judged against fact rather than against the
README.

- Branch base: `f72a8cc` (2 Sep 2026, "Merge pull request #52")
- Upstream: `https://github.com/Hexadecinull/VineOS.git`, renamed to the
  `upstream` remote so a local branch cannot be pushed there by accident
- Working tree at branch creation: clean

## What is proven to work

Only the following has been verified by reading the code and, where
noted, by compiling a standalone equivalent:

| Area | Status | Where |
|---|---|---|
| Kotlin layering: UI -> ViewModel -> `VineVMManager` -> JNI | present, coherent | `app/src/main/java/com/hexadecinull/vineos/` |
| JNI surface (`initialize`, `startInstance`, `attachSurface`, `sendTouchEvent`, ...) | complete declaration/export pairs | `native/VineRuntime.kt`, `cpp/vine_runtime.cpp` |
| Loop-mount of a rootfs image (ext4, squashfs fallback) | implemented | `cpp/container/namespace_manager.cpp:105` |
| Namespace setup and `pivot_root` with `chroot` fallback | implemented | `cpp/container/namespace_manager.cpp:253` |
| ARMv7 `binfmt_misc` rule (magic/mask verified correct for ELF32 LE ARM) | implemented | `cpp/container/namespace_manager.cpp:214` |
| uinput multitouch type B registration and event stream | implemented | `cpp/input/uinput_bridge.cpp` |
| AArch32 host detection, four ordered probes | implemented | `cpp/utils/vine_utils.cpp:122` |
| Compose UI, Room, Hilt, DataStore | present, unit-tested in Kotlin | `app/src/test/` |

## What the code does not do yet

These are gaps in the base, not regressions to be fixed by the migration.

1. **No path from a `.vrom` file to a bootable rootfs.** ROMs are stored as
   a zip with an embedded `manifest.json` (`data/repository/ROMRepository.kt:157`),
   while the container expects `<instance>/rootfs.img` (`cpp/vine_runtime.cpp:92`).
   Nothing extracts one into the other.
2. **No 32-bit guest execution on arm64-only hosts.** `qemu_launcher.cpp`
   expects `jniLibs/<abi>/libqemu_arm.so` (`cpp/qemu_bridge/qemu_launcher.cpp:11`);
   no such directory exists in the repository, and `BUILDING.md` instructs
   building it separately.
3. **No rootless start path.** `Container::start()` calls `unshare` and
   `pivot_root` from the app process with no `CLONE_NEWUSER`
   (`cpp/container/namespace_manager.cpp:272` for the `unshare` call).
   Shizuku is wired only to `probeNamespaces()`
   (`shizuku/ShizukuManager.kt:48`), never to container launch.
4. **Framebuffer display is unlikely to work on stock Android 8+ devices.**
   `FramebufferBridge` opens the path given to it, which
   `startInstance` sets to `<rootfs>/dev/graphics/fb0`
   (`cpp/vine_runtime.cpp:105`). That is a legacy FBDEV node; modern hosts
   expose display through HWC/gralloc instead.
5. **No native tests.** Stated in `docs/ARCHITECTURE.md:207` and true of
   the tree.

## Documentation that outruns the code

Recorded here only so the migration does not treat these as settled
behavior:

- README line 45-46 says VineOS runs "without requiring root on most
  paths". The container engine has no such path: every start does
  `unshare`/`pivot_root` as the app UID.
- README line 81 describes Shizuku as a "no-root privilege probe"; the
  roadmap item for it is ticked, and it is accurate as a probe. It is not
  a launch path, and `README.md` also lists `proot` and AVF backends as
  still unchecked.
- `docs/ARCHITECTURE.md` says the loop-mounted image is a `.vrom` rootfs
  image; `.vrom` is the zip package format, not a filesystem image.

## Build facts

- Gradle 9.7.1, AGP 9.3.2, `compileSdk 37`, `minSdk 26`, CMake 3.22.1.
- Native STL is `c++_shared`, so `libc++_shared.so` is packaged per ABI.
- `ndkVersion` is not set in `app/build.gradle.kts`; CI relies on
  `android-actions/setup-android` to resolve it.
- No toolchain in this Termux environment can run the Android Gradle
  build (no SDK, no AGP). Verification of native changes happens through
  standalone compilation of the affected source files, not through
  `assembleDebug`.

## Purpose of this branch

Move the native layer from C++17 to Rust in `vine_rt`, keeping the JNI
surface and every Kotlin call site byte-for-byte identical. Each ported
module gets a standalone test that runs on the Termux host before the
Android build is attempted.
