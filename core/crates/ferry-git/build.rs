//! Builds the one piece of C in this crate, and only for Android on x86_64:
//! a `strcasecmp` that compares as POSIX says (ARCHITECTURE §7.9). For every
//! other target it does nothing.

// How a build script speaks to cargo.
#![allow(clippy::print_stdout)]

const SOURCE: &str = "src/android/strcasecmp.c";

fn main() {
    println!("cargo::rerun-if-changed={SOURCE}");
    let is = |what: &str, value: &str| std::env::var(what).is_ok_and(|is| is == value);
    if !is("CARGO_CFG_TARGET_OS", "android") || !is("CARGO_CFG_TARGET_ARCH", "x86_64") {
        return;
    }
    cc::Build::new()
        .file(SOURCE)
        // Or the compiler may take the loop for the function it is in.
        .flag("-fno-builtin")
        .warnings_into_errors(true)
        // Whole: the linker has it before it looks in the C library.
        .link_lib_modifier("+whole-archive")
        .compile("ferry_strcasecmp");
}
