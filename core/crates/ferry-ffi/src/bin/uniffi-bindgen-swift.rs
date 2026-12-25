//! UniFFI's Swift binding generator, built from the same UniFFI version the
//! library links. `make bindings-swift` runs it against the built library.

fn main() {
    uniffi::uniffi_bindgen_swift();
}
