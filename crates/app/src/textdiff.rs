//! Confronto tra due testi, un paragrafo alla volta.

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Same(String),
    Added(String),
    Removed(String),
    /// Paragrafi uguali non mostrati.
    Skipped(usize),
}

/// Paragrafi uguali lasciati attorno a ogni differenza.
const AROUND: usize = 1;
/// Oltre questa misura la parte centrale si confronta senza cercare gli spostamenti.
const MAX_CELLS: usize = 16_000_000;

/// Differenze da `a` a `b`; i tratti uguali lunghi sono abbreviati.
pub fn paragraphs(a: &str, b: &str) -> Vec<Change> {
    let split = |t: &str| -> Vec<String> {
        t.split("\n\n")
            .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|p| !p.is_empty())
            .collect()
    };
    shorten(diff(&split(a), &split(b)))
}

fn diff(a: &[String], b: &[String]) -> Vec<Change> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (ra, rb) = (&a[head..], &b[head..]);
    let tail = ra
        .iter()
        .rev()
        .zip(rb.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (ma, mb) = (&ra[..ra.len() - tail], &rb[..rb.len() - tail]);
    let mut out: Vec<Change> = a[..head].iter().cloned().map(Change::Same).collect();
    if (ma.len() + 1) * (mb.len() + 1) > MAX_CELLS {
        out.extend(ma.iter().cloned().map(Change::Removed));
        out.extend(mb.iter().cloned().map(Change::Added));
    } else {
        // piu' lunga sottosequenza comune
        let w = mb.len() + 1;
        let mut t = vec![0u32; (ma.len() + 1) * w];
        for i in (0..ma.len()).rev() {
            for j in (0..mb.len()).rev() {
                t[i * w + j] = if ma[i] == mb[j] {
                    t[(i + 1) * w + j + 1] + 1
                } else {
                    t[(i + 1) * w + j].max(t[i * w + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < ma.len() || j < mb.len() {
            if i < ma.len() && j < mb.len() && ma[i] == mb[j] {
                out.push(Change::Same(ma[i].clone()));
                i += 1;
                j += 1;
            } else if j == mb.len() || i < ma.len() && t[(i + 1) * w + j] >= t[i * w + j + 1] {
                out.push(Change::Removed(ma[i].clone()));
                i += 1;
            } else {
                out.push(Change::Added(mb[j].clone()));
                j += 1;
            }
        }
    }
    out.extend(ra[ra.len() - tail..].iter().cloned().map(Change::Same));
    out
}

fn shorten(all: Vec<Change>) -> Vec<Change> {
    let near: Vec<bool> = (0..all.len())
        .map(|i| {
            let from = i.saturating_sub(AROUND);
            all[from..(i + AROUND + 1).min(all.len())]
                .iter()
                .any(|c| !matches!(c, Change::Same(_)))
        })
        .collect();
    let mut out = Vec::new();
    let mut skipped = 0;
    for (c, near) in all.into_iter().zip(near) {
        if near {
            if skipped > 0 {
                out.push(Change::Skipped(std::mem::take(&mut skipped)));
            }
            out.push(c);
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        out.push(Change::Skipped(skipped));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_shown_with_a_little_context() {
        let a = "uno\n\ndue\n\ntre\n\nquattro\n\ncinque";
        let b = "uno\n\ndue\n\nTRE\n\nquattro\n\ncinque\n\nsei";
        let s = |t: &str| Change::Same(t.into());
        assert_eq!(
            paragraphs(a, b),
            [
                Change::Skipped(1),
                s("due"),
                Change::Removed("tre".into()),
                Change::Added("TRE".into()),
                s("quattro"),
                s("cinque"),
                Change::Added("sei".into()),
            ]
        );
        // spazi e a capo non sono differenze
        assert_eq!(paragraphs("a  b\n\nc", "a\nb\n\nc"), [Change::Skipped(2)]);
        assert_eq!(paragraphs("", "x"), [Change::Added("x".into())]);
    }

    #[test]
    fn very_long_texts_are_still_quick() {
        let long = |p: &str| {
            (0..9000)
                .map(|i| format!("{p}{i}"))
                .collect::<Vec<_>>()
                .join("\n\n")
        };
        let t = std::time::Instant::now();
        assert_eq!(paragraphs(&long("a"), &long("b")).len(), 18_000);
        assert!(t.elapsed().as_secs() < 5);
    }
}
