//! La web como biblioteca: `main.rs` la arranca y `fuzz/` la prueba con
//! entradas raras (cargo-fuzz), sin base de datos ni red.

pub mod aitrap;
pub mod app;
#[cfg(test)]
mod app_tests;
pub mod article;
pub mod conexiones;
pub mod config;
pub mod contact;
pub mod content;
pub mod forge;
pub mod live;
pub mod minify;
pub mod notify;
pub mod og;
pub mod render;
pub mod security;
pub mod servidor;
pub mod unit;
pub mod visits;
