//! Encrypted container: `magic | version | [kdf] | m | t | p | salt | nonce | AES-GCM(ct+tag)`.
//! The whole header is authenticated as AAD, so any tampering fails the GCM tag.

use crate::VaultError;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 4] = b"CVLT";
/// Current container version (v1 had no KDF id byte; still readable).
pub const VERSION: u8 = 2;
const KDF_ARGON2ID: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;

pub type KeyBytes = Zeroizing<[u8; 32]>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl KdfParams {
    /// 64 MiB / 3 iterations on `Eco`, 256 MiB on `Workstation` (§5.8).
    pub fn for_profile(profile: &str) -> Self {
        match profile {
            "workstation" => Self {
                m_kib: 256 * 1024,
                t: 3,
                p: 2,
            },
            "balanced" => Self {
                m_kib: 128 * 1024,
                t: 3,
                p: 2,
            },
            _ => Self {
                m_kib: 64 * 1024,
                t: 3,
                p: 1,
            },
        }
    }

    /// Cheap parameters for unit tests only.
    pub fn for_tests() -> Self {
        Self {
            m_kib: 64,
            t: 1,
            p: 1,
        }
    }
}

pub fn random_bytes<const N: usize>() -> Result<[u8; N], VaultError> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| VaultError::Crypto(format!("rng: {e}")))?;
    Ok(b)
}

pub fn derive_key(password: &[u8], salt: &[u8], p: KdfParams) -> Result<KeyBytes, VaultError> {
    let params = Params::new(p.m_kib, p.t, p.p, Some(32))
        .map_err(|e| VaultError::Crypto(format!("kdf params: {e}")))?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password, salt, out.as_mut())
        .map_err(|e| VaultError::Crypto(format!("kdf: {e}")))?;
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub version: u8,
    pub params: KdfParams,
    pub salt: [u8; SALT_LEN],
}

impl Header {
    pub fn new(params: KdfParams) -> Result<Self, VaultError> {
        Ok(Self {
            version: VERSION,
            params,
            salt: random_bytes::<SALT_LEN>()?,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(34);
        v.extend_from_slice(MAGIC);
        v.push(self.version);
        if self.version >= 2 {
            v.push(KDF_ARGON2ID);
        }
        v.extend_from_slice(&self.params.m_kib.to_le_bytes());
        v.extend_from_slice(&self.params.t.to_le_bytes());
        v.extend_from_slice(&self.params.p.to_le_bytes());
        v.extend_from_slice(&self.salt);
        v
    }

    /// Returns the header and its encoded length.
    pub fn decode(b: &[u8]) -> Result<(Self, usize), VaultError> {
        if b.len() < 5 || &b[..4] != MAGIC {
            return Err(VaultError::Corrupt("not a Chrust vault".into()));
        }
        let version = b[4];
        let mut pos = 5;
        match version {
            1 => {}
            2 => {
                if b.get(pos) != Some(&KDF_ARGON2ID) {
                    return Err(VaultError::Corrupt("unknown KDF".into()));
                }
                pos += 1;
            }
            v => return Err(VaultError::Corrupt(format!("unsupported version {v}"))),
        }
        let need = pos + 12 + SALT_LEN;
        if b.len() < need {
            return Err(VaultError::Corrupt("truncated header".into()));
        }
        let rd = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let params = KdfParams {
            m_kib: rd(pos),
            t: rd(pos + 4),
            p: rd(pos + 8),
        };
        // Refuse absurd parameters from a hostile file (memory exhaustion).
        if params.m_kib > 2 * 1024 * 1024 || params.t > 64 || params.p > 16 || params.m_kib < 8 {
            return Err(VaultError::Corrupt("unreasonable KDF parameters".into()));
        }
        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&b[pos + 12..need]);
        Ok((
            Self {
                version,
                params,
                salt,
            },
            need,
        ))
    }
}

fn cipher(key: &[u8; 32]) -> Aes256Gcm {
    Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key))
}

/// Encrypts `plaintext` with an already derived key (fresh random nonce every call).
pub fn seal_with_key(
    key: &[u8; 32],
    header: &Header,
    plaintext: &[u8],
) -> Result<Vec<u8>, VaultError> {
    let aad = header.encode();
    let nonce_bytes = random_bytes::<NONCE_LEN>()?;
    let ct = cipher(key)
        .encrypt(
            &Nonce::from(nonce_bytes),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| VaultError::Crypto("encryption failed".into()))?;
    let mut out = aad;
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn open_with_key(
    key: &[u8; 32],
    blob: &[u8],
) -> Result<(Header, Zeroizing<Vec<u8>>), VaultError> {
    let (header, hlen) = Header::decode(blob)?;
    open_body(key, &header, blob, hlen)
}

fn open_body(
    key: &[u8; 32],
    header: &Header,
    blob: &[u8],
    hlen: usize,
) -> Result<(Header, Zeroizing<Vec<u8>>), VaultError> {
    if blob.len() < hlen + NONCE_LEN + 16 {
        return Err(VaultError::Corrupt("truncated".into()));
    }
    let aad = &blob[..hlen];
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&blob[hlen..hlen + NONCE_LEN]);
    let pt = cipher(key)
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &blob[hlen + NONCE_LEN..],
                aad,
            },
        )
        .map_err(|_| VaultError::WrongPasswordOrTampered)?;
    Ok((header.clone(), Zeroizing::new(pt)))
}

/// Password-based: derives the key from the header's salt and parameters.
pub fn open_with_password(
    password: &str,
    blob: &[u8],
) -> Result<(Header, KeyBytes, Zeroizing<Vec<u8>>), VaultError> {
    let (header, hlen) = Header::decode(blob)?;
    let key = derive_key(password.as_bytes(), &header.salt, header.params)?;
    let (h, pt) = open_body(&key, &header, blob, hlen)?;
    Ok((h, key, pt))
}

/// One-shot: new random salt, derive, encrypt. Used by the sync bundle.
pub fn seal_with_password(
    password: &str,
    params: KdfParams,
    plaintext: &[u8],
) -> Result<Vec<u8>, VaultError> {
    let header = Header::new(params)?;
    let key = derive_key(password.as_bytes(), &header.salt, params)?;
    seal_with_key(&key, &header, plaintext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_wrong_password_and_tamper() {
        let blob = seal_with_password("pw", KdfParams::for_tests(), b"segreto").unwrap();
        let (_, _, pt) = open_with_password("pw", &blob).unwrap();
        assert_eq!(&pt[..], b"segreto");
        assert!(matches!(
            open_with_password("sbagliata", &blob),
            Err(VaultError::WrongPasswordOrTampered)
        ));
        for i in [6usize, 20, blob.len() - 1, blob.len() / 2 + 20] {
            let mut t = blob.clone();
            t[i] ^= 1;
            assert!(
                open_with_password("pw", &t).is_err(),
                "byte {i} tamper not detected"
            );
        }
    }

    #[test]
    fn nonce_is_fresh_every_time() {
        let h = Header::new(KdfParams::for_tests()).unwrap();
        let k = derive_key(b"x", &h.salt, h.params).unwrap();
        let a = seal_with_key(&k, &h, b"same").unwrap();
        let b = seal_with_key(&k, &h, b"same").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn rejects_hostile_headers() {
        let mut h = Header::new(KdfParams::for_tests()).unwrap().encode();
        h[6..10].copy_from_slice(&u32::MAX.to_le_bytes());
        h.extend_from_slice(&[0u8; 40]);
        assert!(Header::decode(&h).is_err());
        assert!(Header::decode(b"XXXX").is_err());
    }
}
