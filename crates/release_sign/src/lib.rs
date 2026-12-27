//! Firma Ed25519 degli aggiornamenti: versione + SHA-256 dell'eseguibile.
//!
//! Il browser usa solo la verifica (`verify`) con le chiavi pubbliche incorporate; la chiave
//! privata esiste solo nel file protetto da password creato da `chrust-firma`.

pub mod personal;

use ring::signature::{ED25519, Ed25519KeyPair, KeyPair as _, UnparsedPublicKey};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use zeroize::Zeroizing;

/// Separazione di dominio: una firma fatta per altro non vale come aggiornamento.
const CONTEXT: &str = "chrust-update-v1";
/// Altri file della stessa release: la firma nomina anche il file, cosi' uno non puo' passare per
/// un altro, ne' per un aggiornamento di Chrust.
const FILE_CONTEXT: &str = "chrust-file-v1";
const KEY_MAGIC: &[u8; 16] = b"CHRUST-FIRMA-V1\0";

#[derive(Debug, thiserror::Error)]
pub enum SignError {
    #[error("nessuna chiave pubblica configurata in questa copia di Chrust")]
    NoPublicKey,
    #[error("firma dell'aggiornamento non valida: file non pubblicato dall'autore")]
    BadSignature,
    #[error("versione o impronta non valide")]
    BadInput,
    #[error("file di chiave non valido o password errata")]
    BadKeyFile,
    #[error("{0}")]
    Crypto(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, SignError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicKey(pub [u8; 32]);

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Righe utili di un file di testo: senza commenti (`#`) e righe vuote.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// Chiavi pubbliche, una per riga in esadecimale (piu' di una durante un cambio di chiave).
pub fn parse_public_keys(text: &str) -> Vec<PublicKey> {
    lines(text)
        .filter_map(|l| from_hex::<32>(l).map(PublicKey))
        .collect()
}

/// Testo firmato. `None` se la versione non e' `n.n.n` o l'impronta non e' uno SHA-256.
fn message(version: &str, sha256: &str) -> Option<Vec<u8>> {
    let version_ok = version.len() <= 32
        && version.split('.').count() >= 2
        && version
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    let hash: [u8; 32] = from_hex(sha256)?;
    version_ok
        .then(|| format!("{CONTEXT}\nversion={version}\nsha256={}\n", to_hex(&hash)).into_bytes())
}

/// Testo firmato per un file che non e' Chrust. `None` se il nome non e' un nome di file semplice.
fn file_message(name: &str, version: &str, sha256: &str) -> Option<Vec<u8>> {
    let plain = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'));
    let rest = message(version, sha256)?;
    let rest = rest.strip_prefix(CONTEXT.as_bytes())?;
    plain.then(|| [format!("{FILE_CONTEXT}\nfile={name}").as_bytes(), rest].concat())
}

/// Accetta solo se una delle chiavi ha firmato esattamente questa versione e questa impronta.
pub fn verify(keys: &[PublicKey], version: &str, sha256: &str, signature: &str) -> Result<()> {
    check(keys, message(version, sha256), signature)
}

/// Come [`verify`], per il file `name` pubblicato con la versione `version` di Chrust.
pub fn verify_file(
    keys: &[PublicKey],
    name: &str,
    version: &str,
    sha256: &str,
    signature: &str,
) -> Result<()> {
    check(keys, file_message(name, version, sha256), signature)
}

fn check(keys: &[PublicKey], message: Option<Vec<u8>>, signature: &str) -> Result<()> {
    if keys.is_empty() {
        return Err(SignError::NoPublicKey);
    }
    let msg = message.ok_or(SignError::BadInput)?;
    let sig: [u8; 64] = lines(signature)
        .next()
        .and_then(from_hex)
        .ok_or(SignError::BadSignature)?;
    keys.iter()
        .any(|k| {
            UnparsedPublicKey::new(&ED25519, k.0)
                .verify(&msg, &sig)
                .is_ok()
        })
        .then_some(())
        .ok_or(SignError::BadSignature)
}

pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(to_hex(&hasher.finalize()))
}

/// Chiave privata in memoria (azzerata alla chiusura).
pub struct PrivateKey(Zeroizing<[u8; 32]>);

impl PrivateKey {
    pub fn generate() -> Result<Self> {
        let seed =
            vault::container::random_bytes::<32>().map_err(|e| SignError::Crypto(e.to_string()))?;
        Ok(Self(Zeroizing::new(seed)))
    }

    fn pair(&self) -> Result<Ed25519KeyPair> {
        Ed25519KeyPair::from_seed_unchecked(self.0.as_ref())
            .map_err(|e| SignError::Crypto(e.to_string()))
    }

    pub fn public(&self) -> Result<PublicKey> {
        let pair = self.pair()?;
        let raw: [u8; 32] = pair
            .public_key()
            .as_ref()
            .try_into()
            .map_err(|_| SignError::BadKeyFile)?;
        Ok(PublicKey(raw))
    }

    pub fn sign(&self, version: &str, sha256: &str) -> Result<String> {
        let msg = message(version, sha256).ok_or(SignError::BadInput)?;
        Ok(to_hex(self.pair()?.sign(&msg).as_ref()))
    }

    pub fn sign_file(&self, name: &str, version: &str, sha256: &str) -> Result<String> {
        let msg = file_message(name, version, sha256).ok_or(SignError::BadInput)?;
        Ok(to_hex(self.pair()?.sign(&msg).as_ref()))
    }

    /// Contenuto del file di chiave, cifrato con la password (Argon2id + AES-256-GCM).
    pub fn seal(&self, password: &str, params: vault::container::KdfParams) -> Result<Vec<u8>> {
        let mut plain = Zeroizing::new(KEY_MAGIC.to_vec());
        plain.extend_from_slice(self.0.as_ref());
        vault::container::seal_with_password(password, params, &plain)
            .map_err(|e| SignError::Crypto(e.to_string()))
    }

    pub fn open(sealed: &[u8], password: &str) -> Result<Self> {
        let (_, _, plain) = vault::container::open_with_password(password, sealed)
            .map_err(|_| SignError::BadKeyFile)?;
        let seed = plain
            .strip_prefix(KEY_MAGIC.as_slice())
            .and_then(|s| <[u8; 32]>::try_from(s).ok())
            .ok_or(SignError::BadKeyFile)?;
        Ok(Self(Zeroizing::new(seed)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_version_and_hash_verify() {
        let key = PrivateKey::generate().unwrap();
        let keys = [key.public().unwrap()];
        let hash = "ab".repeat(32);
        let sig = key.sign("1.6.0", &hash).unwrap();
        verify(&keys, "1.6.0", &hash, &sig).unwrap();
        verify(
            &keys,
            "1.6.0",
            &hash.to_uppercase(),
            &format!("# Chrust\r\n{sig}\r\n"),
        )
        .unwrap();
        // una versione firmata non puo' essere ripubblicata con un altro numero
        assert!(verify(&keys, "1.7.0", &hash, &sig).is_err());
        assert!(verify(&keys, "1.6.0", &"ac".repeat(32), &sig).is_err());
        let mut bad = sig.clone().into_bytes();
        bad[10] = if bad[10] == b'0' { b'1' } else { b'0' };
        assert!(verify(&keys, "1.6.0", &hash, std::str::from_utf8(&bad).unwrap()).is_err());
        for junk in ["", "zz", &sig[..100], &"0".repeat(128)] {
            assert!(verify(&keys, "1.6.0", &hash, junk).is_err());
        }
    }

    #[test]
    fn a_signed_file_cannot_pass_for_another() {
        let key = PrivateKey::generate().unwrap();
        let keys = [key.public().unwrap()];
        let hash = "ab".repeat(32);
        let sig = key.sign_file("rustpass.exe", "1.10.0", &hash).unwrap();
        verify_file(&keys, "rustpass.exe", "1.10.0", &hash, &sig).unwrap();
        // altro file, altra versione, altro contenuto, oppure un aggiornamento di Chrust
        assert!(verify_file(&keys, "altro.exe", "1.10.0", &hash, &sig).is_err());
        assert!(verify_file(&keys, "rustpass.exe", "1.10.1", &hash, &sig).is_err());
        assert!(verify_file(&keys, "rustpass.exe", "1.10.0", &"ac".repeat(32), &sig).is_err());
        assert!(verify(&keys, "1.10.0", &hash, &sig).is_err());
        let update = key.sign("1.10.0", &hash).unwrap();
        assert!(verify_file(&keys, "rustpass.exe", "1.10.0", &hash, &update).is_err());
        for bad in ["", "a\nversion=1", "../x.exe", "A.exe"] {
            assert!(key.sign_file(bad, "1.10.0", &hash).is_err(), "{bad}");
        }
    }

    #[test]
    fn unknown_or_missing_keys_are_refused() {
        let (a, b) = (
            PrivateKey::generate().unwrap(),
            PrivateKey::generate().unwrap(),
        );
        let hash = "01".repeat(32);
        let sig = a.sign("2.0", &hash).unwrap();
        assert!(matches!(
            verify(&[], "2.0", &hash, &sig),
            Err(SignError::NoPublicKey)
        ));
        assert!(verify(&[b.public().unwrap()], "2.0", &hash, &sig).is_err());
        // cambio di chiave: basta che una delle due sia quella giusta
        verify(
            &[b.public().unwrap(), a.public().unwrap()],
            "2.0",
            &hash,
            &sig,
        )
        .unwrap();
        assert!(a.sign("1.0\nsha256=x", &hash).is_err());
        assert!(a.sign("1.0", "corto").is_err());
    }

    #[test]
    fn key_file_needs_the_password() {
        let key = PrivateKey::generate().unwrap();
        let params = vault::container::KdfParams::for_tests();
        let mut sealed = key.seal("una password lunga", params).unwrap();
        let back = PrivateKey::open(&sealed, "una password lunga").unwrap();
        assert_eq!(back.public().unwrap(), key.public().unwrap());
        assert!(PrivateKey::open(&sealed, "altra").is_err());
        let n = sealed.len() - 3;
        sealed[n] ^= 1;
        assert!(PrivateKey::open(&sealed, "una password lunga").is_err());
    }

    #[test]
    fn public_key_file_ignores_comments() {
        let k = "0f".repeat(32);
        let text = format!("# chiave\n\n{k}\nnon-valida\n");
        assert_eq!(parse_public_keys(&text), vec![PublicKey([0x0f; 32])]);
        assert!(parse_public_keys("# vuoto\n").is_empty());
    }
}
