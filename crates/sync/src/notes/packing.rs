//! An authenticated record is either legacy Markdown, an independent Zstd
//! frame, or one frame using an independent revision as its dictionary.
//! Each revision is still addressed by SHA-256 of the original Markdown.
//! This layer never reads paths. The caller opens a sealed same-note slot.
use super::REVISION;
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use zstd::{bulk, zstd_safe};

const FULL: &[u8] = b"\xffNUSN2F";
const DELTA: &[u8] = b"\xffNUSN2D";
const DIGEST: usize = 32;
const LEVEL: i32 = 3;

pub fn legacy(bytes: &[u8]) -> bool {
    // No well-formed UTF-8 note begins with 0xff.
    bytes.first() != Some(&0xff)
}

/// Lowercase SHA-256 of the original Markdown, independent of the encoding.
pub fn digest(bytes: &[u8]) -> String {
    let raw: [u8; DIGEST] = Sha256::digest(bytes).into();
    hex(&raw)
}

fn hex(raw: &[u8]) -> String {
    const ALPHABET: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(raw.len() * 2);
    for b in raw {
        out.push(ALPHABET[(b >> 4) as usize] as char);
        out.push(ALPHABET[(b & 15) as usize] as char);
    }
    out
}

pub fn basis(bytes: &[u8]) -> Result<Option<String>> {
    ensure!(bytes.len() <= REVISION, "Oversized Notes record");
    if legacy(bytes) || bytes.starts_with(FULL) {
        return Ok(None);
    }
    let sha = bytes
        .strip_prefix(DELTA)
        .and_then(|b| b.get(..DIGEST))
        .context("Unknown or truncated Notes encoding")?;
    Ok(Some(hex(sha)))
}

fn expand(record: &[u8], dictionary: &[u8]) -> Result<Vec<u8>> {
    if legacy(record) {
        ensure!(record.len() <= REVISION, "Oversized legacy note");
        return Ok(record.to_vec());
    }
    let offset = if dictionary.is_empty() {
        FULL.len()
    } else {
        DELTA.len() + DIGEST
    };
    let frame = record.get(offset..).context("Truncated Notes record")?;
    let length = zstd_safe::get_frame_content_size(frame)
        .ok()
        .flatten()
        .filter(|n| (1..=REVISION as u64).contains(n))
        .context("Invalid Notes output length")?;
    ensure!(
        zstd_safe::find_frame_compressed_size(frame).ok() == Some(frame.len()),
        "Trailing or truncated Notes frame"
    );
    let mut decoder = bulk::Decompressor::with_dictionary(dictionary)?;
    let bytes = decoder.decompress(frame, length as usize)?;
    ensure!(bytes.len() as u64 == length, "Notes length mismatch");
    Ok(bytes)
}

/// No recursion. Check the base hash even if a frame uses only a few
/// bytes of its dictionary. A damaged unused region must also stop recovery.
fn independent(record: &[u8], hash: &str) -> Result<Vec<u8>> {
    ensure!(
        basis(record)?.is_none(),
        "A Notes delta cannot depend on another delta"
    );
    let raw = expand(record, &[])?;
    ensure!(digest(&raw) == hash, "Notes base hash mismatch");
    Ok(raw)
}

pub fn decode(
    record: &[u8],
    hash: &str,
    load: impl FnOnce(&str) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    let Some(base) = basis(record)? else {
        return independent(record, hash);
    };
    ensure!(base != hash, "Invalid Notes self-reference");
    let dictionary = independent(&load(&base)?, &base)?;
    let bytes = expand(record, &dictionary)?;
    ensure!(digest(&bytes) == hash, "Restored note hash mismatch");
    Ok(bytes)
}

fn anchor(
    parent: &str,
    mut load: impl FnMut(&str) -> Result<Option<Vec<u8>>>,
) -> Result<Option<Vec<u8>>> {
    let Some(record) = load(parent)? else {
        return Ok(None);
    };
    if legacy(&record) {
        return Ok(None);
    }
    match basis(&record)? {
        Some(id) => load(&id)?.map(|bytes| independent(&bytes, &id)).transpose(),
        None => independent(&record, parent).map(Some),
    }
}

/// A periodic anchor bounds the number of revisions affected by damage.
/// A large replacement may reset earlier. A raw legacy parent stays
/// eligible for later compaction, so never give it dependent children.
pub fn encode(
    raw: &[u8],
    revision: u64,
    parent: Option<&str>,
    load: impl FnMut(&str) -> Result<Option<Vec<u8>>>,
) -> Result<Vec<u8>> {
    ensure!(
        !raw.is_empty() && raw.len() <= REVISION,
        "Invalid note size"
    );
    let frame = bulk::compress(raw, LEVEL)?;
    let full_size = (FULL.len() + frame.len()).min(raw.len());
    let candidate = parent.filter(|_| revision > 1 && !(revision - 1).is_multiple_of(32));
    if let Some(parent) = candidate {
        if let Some(dictionary) = anchor(parent, load)? {
            let mut compressor = bulk::Compressor::with_dictionary(LEVEL, &dictionary)?;
            let diff = compressor.compress(raw)?;
            if DELTA.len() + DIGEST + diff.len() < full_size {
                return Ok([DELTA, &Sha256::digest(&dictionary)[..], &diff].concat());
            }
        }
    }
    if full_size < raw.len() {
        Ok([FULL, &frame].concat())
    } else {
        Ok(raw.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn fieldbook() -> Vec<u8> {
        (0..800)
            .map(|i| format!("- Survey {i} · mañana 🌦\r\n"))
            .collect::<String>()
            .into_bytes()
    }

    #[test]
    fn random_access_never_follows_a_delta_chain() -> Result<()> {
        let mut records = BTreeMap::<String, Vec<u8>>::new();
        let mut prev = None;
        let mut base = String::new();
        let mut raw = fieldbook();
        for rev in 1..=98 {
            raw.extend_from_slice(format!("entry {rev}\r\n").as_bytes());
            let hash = digest(&raw);
            let record = encode(&raw, rev, prev.as_deref(), |id| {
                Ok(records.get(id).cloned())
            })?;
            if (rev - 1) % 32 == 0 {
                assert!(record.starts_with(FULL));
                base = hash.clone();
            } else {
                assert_eq!(basis(&record)?.as_deref(), Some(base.as_str()));
                assert!(record.len() * 10 < raw.len());
            }
            let decoded = decode(&record, &hash, |id| Ok(records[id].clone()))?;
            assert_eq!(decoded, raw);
            records.insert(hash.clone(), record);
            prev = Some(hash);
        }
        Ok(())
    }

    #[test]
    fn damaged_records_and_missing_or_indirect_dictionaries_fail_closed() -> Result<()> {
        let mut raw = fieldbook();
        let old = digest(&raw);
        assert_eq!(decode(&raw, &old, |_| unreachable!())?, raw);
        let full = encode(&raw, 1, None, |_| unreachable!())?;
        raw[83] = b'!';
        let hash = digest(&raw);
        let diff = encode(&raw, 2, Some(&old), |_| Ok(Some(full.clone())))?;
        assert_eq!(basis(&diff)?.as_deref(), Some(old.as_str()));
        assert!(decode(&diff, &hash, |_| anyhow::bail!("offline")).is_err());
        assert!(decode(&diff, &hash, |_| Ok(diff.clone())).is_err());
        assert!(decode(&diff, &hash, |_| Ok(raw.clone())).is_err());
        assert!(decode(&diff, &old, |_| unreachable!()).is_err());
        assert!(decode(&diff, &"0".repeat(64), |_| Ok(full.clone())).is_err());
        for (r, h) in [(&diff, &hash), (&full, &old)] {
            for n in [1, 6, 7, r.len() - 1] {
                assert!(decode(&r[..n], h, |_| Ok(full.clone())).is_err());
            }
            let mut trailing = r.clone();
            trailing.push(0);
            assert!(decode(&trailing, h, |_| Ok(full.clone())).is_err());
        }
        let large = bulk::compress(&vec![0u8; REVISION + 1], 1)?;
        assert!(decode(&[FULL, &large].concat(), &hash, |_| unreachable!()).is_err());
        assert!(encode(&vec![0u8; REVISION + 1], 2, None, |_| unreachable!()).is_err());
        Ok(())
    }

    #[test]
    fn a_self_contained_copy_wins_when_a_delta_costs_more() -> Result<()> {
        let book = fieldbook();
        let full = encode(&book, 1, None, |_| unreachable!())?;
        let fresh = b"tiny replacement";
        assert_eq!(
            encode(fresh, 2, Some(&digest(&book)), |_| Ok(Some(full.clone())))?,
            fresh
        );
        let repeated = vec![b'a'; 90_000];
        let replacement = encode(&repeated, 2, Some(&digest(&book)), |_| {
            Ok(Some(full.clone()))
        })?;
        assert!(replacement.starts_with(FULL));
        assert_eq!(
            decode(&replacement, &digest(&repeated), |_| unreachable!())?,
            repeated
        );
        Ok(())
    }
}
