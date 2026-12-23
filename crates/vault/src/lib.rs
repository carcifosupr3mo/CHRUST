//! Zero-knowledge password vault: Argon2id + AES-256-GCM, DPAPI and Windows Hello unlock.
#![deny(unsafe_op_in_unsafe_fn)]

pub mod container;
pub mod dpapi;
pub mod generator;
pub mod hello;
mod store;

pub use container::KdfParams;
pub use store::{Entry, Strength, Vault, master_acceptable, normalize_origin, password_strength};

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("crypto: {0}")]
    Crypto(String),
    #[error("corrupt vault: {0}")]
    Corrupt(String),
    #[error("wrong password or tampered data")]
    WrongPasswordOrTampered,
}

pub type Result<T> = std::result::Result<T, VaultError>;
