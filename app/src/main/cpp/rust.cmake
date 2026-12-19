# Rust staticlib for VineOS.
#
# vine_rt is compiled by Cargo, not by CMake, and its libvine_rt.a is linked
# into libvine_runtime.so. Nothing else changes: the JNI surface stays in
# vine_runtime.cpp, so Kotlin sees the same native API it did before.
#
# Path rule: no Cargo-owned path may appear in a ninja OUTPUT or DEPENDS.
# Ninja rejects dependencies outside the build tree ("missing and no known
# rule to make it"), and Cargo's target/ directory is outside it. Cargo runs
# as a plain custom-target command and its archive is copied to a stamp that
# lives under CMAKE_CURRENT_BINARY_DIR; every path ninja sees is then one it
# owns.
#
# Toolchain requirement: the Android Rust targets for the ABI list in
# app/build.gradle.kts must be installed on the build machine
# (rustup target add aarch64-linux-android armv7-linux-androideabi ...).
# CI does this; a local checkout that skips it fails at configure time
# unless VINE_RUST=OFF is passed to CMake.

option(VINE_RUST "Build and link the Rust vine_rt staticlib" ON)

if(VINE_RUST)
    find_program(CARGO_EXECUTABLE cargo)
    if(NOT CARGO_EXECUTABLE)
        message(FATAL_ERROR
            "cargo not found. Install Rust with the Android targets, "
            "or configure with -DVINE_RUST=OFF to build C++ only.")
    endif()

    # CMake's Android ABI name -> Rust target triple.
    if(CMAKE_ANDROID_ARCH_ABI STREQUAL "arm64-v8a")
        set(VINE_RUST_TARGET "aarch64-linux-android")
    elseif(CMAKE_ANDROID_ARCH_ABI STREQUAL "armeabi-v7a")
        set(VINE_RUST_TARGET "armv7-linux-androideabi")
    elseif(CMAKE_ANDROID_ARCH_ABI STREQUAL "x86_64")
        set(VINE_RUST_TARGET "x86_64-linux-android")
    elseif(CMAKE_ANDROID_ARCH_ABI STREQUAL "x86")
        set(VINE_RUST_TARGET "i686-linux-android")
    else()
        message(FATAL_ERROR
            "No Rust target mapping for ABI '${CMAKE_ANDROID_ARCH_ABI}'")
    endif()

    # This file lives in app/src/main/cpp, so the repository root is four
    # levels up: cpp -> main -> src -> app.
    set(VINE_RUST_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../../../rust/vine_rt")
    get_filename_component(VINE_RUST_DIR "${VINE_RUST_DIR}" ABSOLUTE)

    if(NOT EXISTS "${VINE_RUST_DIR}/Cargo.toml")
        message(FATAL_ERROR
            "Rust crate not found at ${VINE_RUST_DIR}. Expected Cargo.toml "
            "four levels above ${CMAKE_CURRENT_SOURCE_DIR}.")
    endif()

    # Cargo's debug profile is called "dev" inside the manifest but its
    # output directory is target/<triple>/debug. The directory name is what
    # the path below needs, so this is "debug", not "dev".
    set(VINE_CARGO_RELEASE_ARG "")
    if(CMAKE_BUILD_TYPE STREQUAL "Debug")
        set(VINE_CARGO_PROFILE "debug")
    else()
        set(VINE_CARGO_PROFILE "release")
        set(VINE_CARGO_RELEASE_ARG "--release")
    endif()

    # Where Cargo actually writes.
    set(VINE_RUST_STATICLIB
        "${VINE_RUST_DIR}/target/${VINE_RUST_TARGET}/${VINE_CARGO_PROFILE}/libvine_rt.a")

    # Where ninja thinks it lives. Nothing under ${VINE_RUST_DIR} is ever
    # named in a DEPENDS or OUTPUT below.
    set(VINE_RUST_STATICLIB_OUT
        "${CMAKE_CURRENT_BINARY_DIR}/vine_rt/${VINE_RUST_TARGET}/${VINE_CARGO_PROFILE}/libvine_rt.a")

    add_custom_target(vine_rt_cargo
        COMMAND "${CARGO_EXECUTABLE}" build
                --manifest-path "${VINE_RUST_DIR}/Cargo.toml"
                --target "${VINE_RUST_TARGET}"
                ${VINE_CARGO_RELEASE_ARG}
        COMMAND ${CMAKE_COMMAND} -E make_directory
                "${CMAKE_CURRENT_BINARY_DIR}/vine_rt/${VINE_RUST_TARGET}/${VINE_CARGO_PROFILE}"
        COMMAND ${CMAKE_COMMAND} -E copy_if_different
                "${VINE_RUST_STATICLIB}" "${VINE_RUST_STATICLIB_OUT}"
        WORKING_DIRECTORY "${VINE_RUST_DIR}"
        BYPRODUCTS "${VINE_RUST_STATICLIB_OUT}"
        COMMENT "cargo build vine_rt (${VINE_RUST_TARGET}, ${VINE_CARGO_PROFILE})"
        VERBATIM)

    add_library(vine_rt STATIC IMPORTED GLOBAL)
    set_target_properties(vine_rt PROPERTIES
        IMPORTED_LOCATION "${VINE_RUST_STATICLIB_OUT}")
    add_dependencies(vine_rt vine_rt_cargo)

    # A Rust staticlib references the C library symbols it uses. Cargo links
    # those for cdylib/binaries, not for staticlib, so the consumer supplies
    # them; libc and libc++ are already in the link line.
    target_link_libraries(vine_runtime
        PRIVATE
        vine_rt
    )
    # A custom target is not a file dependency, so order the linker after it
    # explicitly.
    add_dependencies(vine_runtime vine_rt_cargo)

    message(STATUS "VineOS Rust: target=${VINE_RUST_TARGET} "
                   "profile=${VINE_CARGO_PROFILE}")
endif()
