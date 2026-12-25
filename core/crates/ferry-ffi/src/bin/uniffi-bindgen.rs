//! UniFFI's general binding generator, built from the same UniFFI version
//! the library links. `make bindings-kotlin` will use it (phase 4).

fn main() {
    uniffi::uniffi_bindgen_main();
}
