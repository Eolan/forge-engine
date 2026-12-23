//! The demo's main thread gets 8 MiB of stack on Windows, where a program's default is 1 MiB
//! (#455): the app's own frames (a frame's work inlined into the event handler, the loading, the
//! arguments) take most of a mebibyte, and the tier without rays went over it at its first frame.
//! Linux gives its main thread 8 MiB already.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}
