//! Password generator (uniform sampling by rejection, OS randomness).

use crate::VaultError;

#[derive(Debug, Clone, Copy)]
pub struct GenOptions {
    pub length: usize,
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
}

impl Default for GenOptions {
    fn default() -> Self {
        Self {
            length: 20,
            lower: true,
            upper: true,
            digits: true,
            symbols: true,
        }
    }
}

const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
const DIGITS: &[u8] = b"23456789";
const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{};:,.?";

fn pick(set: &[u8]) -> Result<u8, VaultError> {
    // Rejection sampling avoids modulo bias.
    let limit = 256 - (256 % set.len());
    loop {
        let b = crate::container::random_bytes::<1>()?[0] as usize;
        if b < limit {
            return Ok(set[b % set.len()]);
        }
    }
}

/// Generates a password containing at least one character of every enabled class.
pub fn generate(opts: GenOptions) -> Result<String, VaultError> {
    let mut classes: Vec<&[u8]> = Vec::new();
    if opts.lower {
        classes.push(LOWER);
    }
    if opts.upper {
        classes.push(UPPER);
    }
    if opts.digits {
        classes.push(DIGITS);
    }
    if opts.symbols {
        classes.push(SYMBOLS);
    }
    if classes.is_empty() {
        classes.push(LOWER);
    }
    let len = opts.length.clamp(classes.len().max(8), 128);
    let all: Vec<u8> = classes.iter().flat_map(|c| c.iter().copied()).collect();
    let mut out: Vec<u8> = Vec::with_capacity(len);
    for c in &classes {
        out.push(pick(c)?);
    }
    while out.len() < len {
        out.push(pick(&all)?);
    }
    // Fisher-Yates so the guaranteed characters are not always first.
    for i in (1..out.len()).rev() {
        let limit = 65536 - (65536 % (i + 1));
        let j = loop {
            let r = crate::container::random_bytes::<2>()?;
            let v = u16::from_le_bytes(r) as usize;
            if v < limit {
                break v % (i + 1);
            }
        };
        out.swap(i, j);
    }
    Ok(String::from_utf8(out).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_and_classes() {
        for _ in 0..50 {
            let p = generate(GenOptions::default()).unwrap();
            assert_eq!(p.len(), 20);
            assert!(p.bytes().any(|b| b.is_ascii_lowercase()));
            assert!(p.bytes().any(|b| b.is_ascii_uppercase()));
            assert!(p.bytes().any(|b| b.is_ascii_digit()));
            assert!(p.bytes().any(|b| !b.is_ascii_alphanumeric()));
        }
    }

    #[test]
    fn digits_only_and_clamp() {
        let p = generate(GenOptions {
            length: 4,
            lower: false,
            upper: false,
            digits: true,
            symbols: false,
        })
        .unwrap();
        assert_eq!(p.len(), 8);
        assert!(p.bytes().all(|b| b.is_ascii_digit()));
        assert_ne!(
            generate(GenOptions::default()).unwrap(),
            generate(GenOptions::default()).unwrap()
        );
    }
}
