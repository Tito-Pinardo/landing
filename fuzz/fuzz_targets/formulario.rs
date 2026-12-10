//! El formulario de contacto tal como llega (urlencoded) por validación,
//! campo trampa y detección de IA. No puede caerse con ninguna entrada.
#![no_main]

use landing::{aitrap, contact::ContactForm};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(form) = serde_urlencoded::from_bytes::<ContactForm>(data) else {
        return;
    };
    let _ = form.is_spam_trap();
    let _ = aitrap::detect(&form, "canario-de-pruebas");
    if let Ok(msg) = form.validate() {
        // Lo que se da por bueno cumple los límites que promete.
        assert!(msg.name.chars().count() <= 100);
        assert!(msg.message.chars().count() <= 5000);
        assert!(msg.email.len() <= 254 && msg.email.contains('@'));
    }
});
