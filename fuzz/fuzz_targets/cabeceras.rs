//! Cabeceras que se leen a mano: idioma preferido (Accept-Language), IP del
//! cliente detrás del proxy y origen del formulario.
#![no_main]

use std::net::SocketAddr;

use axum::{
    extract::ConnectInfo,
    http::{HeaderMap, HeaderValue},
};
use landing::{app, security};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(value) = HeaderValue::from_bytes(data) else {
        return;
    };
    let mut h = HeaderMap::new();
    for name in ["accept-language", "cf-connecting-ip", "x-real-ip", "origin", "sec-fetch-site"] {
        h.insert(name, value.clone());
    }
    let _ = app::preferred_lang(&h);
    let peer = ConnectInfo(SocketAddr::from(([198, 51, 100, 1], 1234)));
    let _ = security::client_ip(&h, Some(&peer), true);
    let _ = security::same_origin(&h, "https://example.org");
});
