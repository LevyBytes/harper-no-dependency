//! The browser's console, for warnings and panics.
//!
//! The crate is also built for the host, where its tests run. There is no JavaScript to call
//! there, so both go to standard error.

use std::panic;
use std::sync::Once;

use wasm_bindgen::prelude::wasm_bindgen;

/// Whether there is JavaScript to call. Anywhere else, the functions imported below panic.
const HAS_JAVASCRIPT: bool = cfg!(all(target_arch = "wasm32", target_os = "unknown"));

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn console_error(text: &str);

    #[wasm_bindgen(js_namespace = console, js_name = warn)]
    fn console_warn(text: &str);

    /// JavaScript's own error, made only for the stack that it records.
    type Error;

    #[wasm_bindgen(constructor)]
    fn new() -> Error;

    // Every browser has this property, but no standard asks for it.
    #[wasm_bindgen(method, getter)]
    fn stack(this: &Error) -> Option<String>;
}

/// Write a warning to the console.
pub fn warn(message: &str) {
    if HAS_JAVASCRIPT {
        console_warn(message);
    } else {
        eprintln!("{message}");
    }
}

/// Write every panic to the console, which would otherwise say only that the module reached an
/// unreachable instruction. A second call does nothing.
pub fn set_panic_hook() {
    static SET: Once = Once::new();

    // Elsewhere, the standard library's own hook writes to standard error.
    if HAS_JAVASCRIPT {
        SET.call_once(|| {
            panic::set_hook(Box::new(|info| {
                let stack = Error::new().stack();
                console_error(&panic_report(&info.to_string(), stack.as_deref()));
            }));
        });
    }
}

/// The text for a panic: the message with its place, then the JavaScript stack.
fn panic_report(message: &str, stack: Option<&str>) -> String {
    match stack {
        Some(stack) => format!("{message}\n\nStack:\n\n{stack}"),
        None => message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::panic;

    use super::{panic_report, set_panic_hook, warn};

    #[test]
    fn a_panic_is_reported_with_its_stack() {
        let message = "panicked at harper-wasm/src/lib.rs:1:2:\nno such lint";

        assert_eq!(
            panic_report(message, Some("Error\n    at lint (harper_wasm.js:3:4)")),
            "panicked at harper-wasm/src/lib.rs:1:2:\nno such lint\n\n\
             Stack:\n\nError\n    at lint (harper_wasm.js:3:4)"
        );
        assert_eq!(panic_report(message, None), message);
    }

    #[test]
    fn the_host_does_not_call_javascript() {
        warn("A warning from a test.");

        // The imported functions panic on the host, and a panic inside a panic hook ends the
        // whole test run.
        set_panic_hook();
        set_panic_hook();
        let result = panic::catch_unwind(|| {
            panic!("A panic from a test.");
        });
        assert!(result.is_err());
    }
}
