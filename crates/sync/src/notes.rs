//! Opaque Notes transport independent of the profile manifests. Only the
//! catalog's owner updates that slot. Each immutable revision has a stable
//! directory and a random leaf so independent offline uploads merge in Git.
//! Every copy must authenticate to the same bytes. Callers validate the graph,
//! counters and SHA-256 of each plaintext before accepting it.

use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};

use super::{open, seal, KEY_LEN, MAGIC, NONCE_LEN};

pub mod packing;
pub use packing::digest as revision_hash;

const VERSION: &str = "nus/notes/v1";
const ID: usize = 32;
const OVERHEAD: usize = MAGIC.len() + NONCE_LEN + 16;
const REVISION: usize = 32 << 20;
const CATALOG: usize = 16 << 20;
const ALL_CATALOGS: usize = 64 << 20;
const REPLICAS: usize = 1024;
const COPIES: usize = 32;

fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn slot(key: &[u8; KEY_LEN], label: &str) -> String {
    blake3::keyed_hash(key, format!("{VERSION}/{label}").as_bytes()).to_hex()[..32].to_owned()
}

/// No caller-provided identity is ever used as a path component.
pub struct Store<'a> {
    root: &'a Path,
    key: &'a [u8; KEY_LEN],
    pub(super) namespace: PathBuf,
}

impl<'a> Store<'a> {
    pub fn new(root: &'a Path, key: &'a [u8; KEY_LEN]) -> Self {
        Self {
            root,
            key,
            namespace: root.join(slot(key, "namespace")),
        }
    }

    fn directory(&self, name: &str, create: bool) -> Result<Option<PathBuf>> {
        let dir = self.namespace.join(slot(self.key, name));
        for p in [self.root, &self.namespace, &dir] {
            if !directory(p)? {
                if !create {
                    return Ok(None);
                }
                fs::create_dir_all(p)?;
                ensure!(directory(p)?, "Notes directory disappeared");
                if let Some(parent) = p.parent().filter(|p| !p.as_os_str().is_empty()) {
                    sync_dir(parent)?;
                }
            }
        }
        Ok(Some(dir))
    }

    fn catalog_name(&self, replica: &str) -> String {
        format!("{}.enc", slot(self.key, &format!("replica/{replica}")))
    }

    /// Discover the sender inside each authenticated envelope and check it
    /// against its physical slot. An unreadable catalog fails the whole scan.
    pub fn catalogs(&self) -> Result<Vec<(String, Vec<u8>)>> {
        let Some(dir) = self.directory("catalogs", false)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let mut remaining = ALL_CATALOGS;
        for path in entries(&dir, REPLICAS)? {
            let mut bytes = self.decrypt(&path, ID + CATALOG.min(remaining))?;
            let prefix = bytes.get(..ID).context("Short Notes catalog")?;
            let replica = std::str::from_utf8(prefix)?.to_owned();
            ensure!(
                hex(&replica, ID) && dir.join(self.catalog_name(&replica)) == path,
                "Misplaced Notes catalog"
            );
            bytes.drain(..ID);
            remaining -= bytes.len();
            out.push((replica, bytes));
        }
        out.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    pub fn write_catalog(&self, replica: &str, plain: &[u8]) -> Result<bool> {
        ensure!(hex(replica, ID), "Invalid Notes replica");
        ensure!(plain.len() <= CATALOG, "Notes catalog too large");
        let dir = self
            .directory("catalogs", true)?
            .context("Missing catalog directory")?;
        let path = dir.join(self.catalog_name(replica));
        let mut total = plain.len();
        let mut count = 1;
        let mut replace = false;
        for candidate in entries(&dir, REPLICAS)? {
            if candidate == path {
                let current = self.decrypt(&path, ID + CATALOG)?;
                ensure!(
                    current.starts_with(replica.as_bytes()),
                    "Misplaced Notes catalog"
                );
                if &current[ID..] == plain {
                    return Ok(false);
                }
                replace = true;
            } else {
                count += 1;
                let len = length(&candidate, ID + CATALOG)?;
                total += len.checked_sub(ID).context("Short Notes catalog")?;
                ensure!(total <= ALL_CATALOGS, "Combined Notes catalogs too large");
            }
        }
        ensure!(count <= REPLICAS, "Too many Notes catalogs");
        let body = [replica.as_bytes(), plain].concat();
        self.publish(&path, &body, replace)?;
        ensure!(
            self.decrypt(&path, body.len())? == body,
            "Notes catalog verification failed"
        );
        Ok(true)
    }

    fn revision(&self, id: &str, hash: &str, create: bool) -> Result<Option<PathBuf>> {
        ensure!(
            hex(id, ID) && hex(hash, 64),
            "Invalid Notes revision identity"
        );
        self.directory(&format!("revision/{id}/{hash}"), create)
    }

    /// Cheap presence check for a previously verified revision. Only read()
    /// authenticates the contents, including before retiring an old key.
    pub fn has(&self, id: &str, hash: &str) -> Result<bool> {
        let Some(dir) = self.revision(id, hash, false)? else {
            return Ok(false);
        };
        let paths = entries(&dir, COPIES)?;
        for p in &paths {
            length(p, REVISION)?;
        }
        Ok(!paths.is_empty())
    }

    // Concurrent replicas can pack the same revision differently. A
    // dictionary reference always selects an independent representation.
    // read() separately authenticates and compares every copy of each node.
    fn record(&self, id: &str, hash: &str, independent: bool) -> Result<Option<Vec<u8>>> {
        let Some(dir) = self.revision(id, hash, false)? else {
            return Ok(None);
        };
        for path in entries(&dir, COPIES)? {
            let record = self.decrypt(&path, REVISION)?;
            if !independent || packing::basis(&record)?.is_none() {
                return Ok(Some(record));
            }
        }
        Ok(None)
    }

    pub fn read(&self, id: &str, hash: &str) -> Result<Option<Vec<u8>>> {
        self.read_with_peers(id, hash, &[])
    }

    /// A folder provider may deliver the delta before its dictionary.
    /// Only an absent slot can be supplied by another carrier. A failed
    /// authentication, hash mismatch or indirect reference is an error.
    pub fn read_with_peers(
        &self,
        id: &str,
        hash: &str,
        peers: &[Store<'_>],
    ) -> Result<Option<Vec<u8>>> {
        let Some(dir) = self.revision(id, hash, false)? else {
            return Ok(None);
        };
        let mut result = None;
        for p in entries(&dir, COPIES)? {
            let record = self.decrypt(&p, REVISION)?;
            let bytes = if packing::legacy(&record) {
                record
            } else {
                packing::decode(&record, hash, |base| {
                    if let Some(data) = self.record(id, base, true)? {
                        return Ok(data);
                    }
                    ensure!(
                        !self.has(id, base)?,
                        "A Notes delta cannot depend on another delta"
                    );
                    for other in peers {
                        if let Some(data) = other.record(id, base, true)? {
                            return Ok(data);
                        }
                    }
                    anyhow::bail!("Missing independent Notes base")
                })?
            };
            if let Some(first) = &result {
                ensure!(first == &bytes, "Conflicting copies of a Notes revision");
            } else {
                result = Some(bytes);
            }
        }
        Ok(result)
    }

    pub fn write(&self, id: &str, hash: &str, plain: &[u8]) -> Result<bool> {
        self.put(id, hash, plain, None)
    }

    /// Publish in primary-parent order. Choose a dictionary on the
    /// destination itself, so copying between carriers never creates a
    /// reference to a representation held only on the source.
    pub fn write_version(
        &self,
        id: &str,
        hash: &str,
        plain: &[u8],
        revision: u64,
        parent: Option<&str>,
    ) -> Result<bool> {
        self.put(id, hash, plain, Some((revision, parent)))
    }

    fn put(
        &self,
        id: &str,
        hash: &str,
        plain: &[u8],
        version: Option<(u64, Option<&str>)>,
    ) -> Result<bool> {
        ensure!(plain.len() <= REVISION, "Notes revision too large");
        if let Some(current) = self.read(id, hash)? {
            ensure!(current == plain, "Cannot replace a Notes revision");
            return Ok(false);
        }
        let packed = if let Some((number, parent)) = version {
            Some(packing::encode(plain, number, parent, |h| {
                self.record(id, h, Some(h) != parent)
            })?)
        } else {
            None
        };
        let dir = self
            .revision(id, hash, true)?
            .context("Missing revision directory")?;
        let mut nonce = [0; 16];
        getrandom::getrandom(&mut nonce)
            .map_err(|_| anyhow::anyhow!("No Notes slot randomness"))?;
        let name = format!("{}.enc", &blake3::hash(&nonce).to_hex()[..32]);
        self.publish(&dir.join(name), packed.as_deref().unwrap_or(plain), false)?;
        ensure!(
            self.read(id, hash)?.as_deref() == Some(plain),
            "Notes publication verification failed"
        );
        Ok(true)
    }

    fn decrypt(&self, path: &Path, limit: usize) -> Result<Vec<u8>> {
        let len = length(path, limit)?;
        let mut sealed = Vec::with_capacity(len + OVERHEAD);
        let file = File::open(path)?;
        ensure!(file.metadata()?.is_file(), "Invalid Notes file");
        file.take((limit + OVERHEAD + 1) as u64)
            .read_to_end(&mut sealed)?;
        ensure!(sealed.len() <= limit + OVERHEAD, "Notes file too large");
        open(self.key, &aad(path)?, &sealed).context("Notes authentication failed")
    }

    fn publish(&self, path: &Path, body: &[u8], replace: bool) -> Result<()> {
        let dir = path.parent().context("Missing Notes directory")?;
        let bytes = seal(self.key, &aad(path)?, body);
        if replace {
            super::replace_file(path, &bytes, None, super::Flush::Durable)?;
        } else {
            let mut file = tempfile::Builder::new().prefix(".sync-").tempfile_in(dir)?;
            file.write_all(&bytes)?;
            file.as_file().sync_all()?;
            file.persist_noclobber(path).map_err(|e| e.error)?;
            sync_dir(dir)?;
        }
        Ok(())
    }

    /// Called only after a verified rotation. Reject links and unexpected
    /// entries. Leave other keys and the profile carrier untouched.
    pub fn retire(&self) -> Result<()> {
        if !directory(self.root)? || !directory(&self.namespace)? {
            return Ok(());
        }
        let catalogs = slot(self.key, "catalogs");
        for entry in fs::read_dir(&self.namespace)? {
            let dir = entry?.path();
            if name(&dir)? == ".DS_Store" && metadata(&dir)?.is_some_and(|m| m.is_file()) {
                continue;
            }
            ensure!(
                hex(name(&dir)?, 32) && directory(&dir)?,
                "Unexpected Notes directory"
            );
            let limit = if name(&dir)? == catalogs {
                REPLICAS
            } else {
                COPIES
            };
            for path in entries(&dir, limit)? {
                ensure!(
                    metadata(&path)?.is_some_and(|m| m.is_file()),
                    "Invalid Notes file"
                );
            }
        }
        fs::remove_dir_all(&self.namespace)?;
        sync_dir(self.root)
    }
}

fn name(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|n| n.to_str())
        .context("Invalid Notes slot")
}

// Always use '/' on the wire, including when moving between operating systems.
fn aad(path: &Path) -> Result<String> {
    let dir = path.parent().context("Missing Notes directory")?;
    Ok(format!("{VERSION}/{}/{}", name(dir)?, name(path)?))
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(meta.file_attributes() & 0x400 == 0, "Notes reparse point");
    }
    ensure!(!meta.is_symlink(), "Notes symbolic link");
    Ok(Some(meta))
}

fn directory(path: &Path) -> Result<bool> {
    let Some(meta) = metadata(path)? else {
        return Ok(false);
    };
    ensure!(meta.is_dir(), "Invalid Notes directory");
    Ok(true)
}

fn length(path: &Path, limit: usize) -> Result<usize> {
    let meta = metadata(path)?.context("Notes file disappeared")?;
    ensure!(meta.is_file(), "Invalid Notes file");
    ensure!(
        (OVERHEAD as u64..=(limit + OVERHEAD) as u64).contains(&meta.len()),
        "Invalid sealed Notes file length"
    );
    Ok(meta.len() as usize - OVERHEAD)
}

fn entries(dir: &Path, limit: usize) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for (index, entry) in fs::read_dir(dir)?.enumerate() {
        ensure!(index < limit + 64, "Too many Notes entries");
        let path = entry?.path();
        let leaf = name(&path)?;
        if leaf.starts_with(".sync-") || leaf == ".DS_Store" {
            if let Some(meta) = metadata(&path)? {
                ensure!(meta.is_file(), "Invalid temporary Notes file");
            }
            continue;
        }
        ensure!(
            leaf.strip_suffix(".enc").is_some_and(|stem| hex(stem, 32)),
            "Invalid Notes slot"
        );
        ensure!(paths.len() < limit, "Too many Notes slots");
        paths.push(path);
    }
    Ok(paths)
}

fn sync_dir(_dir: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(_dir)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; KEY_LEN] = [7; KEY_LEN];
    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const NOTE: &str = "1234567890abcdef1234567890abcdef";
    const HASH: &str = "cafe1234cafe1234cafe1234cafe1234cafe1234cafe1234cafe1234cafe1234";
    const TITLE: &[u8] = b"Plans for next year's trip";

    fn object(store: &Store<'_>, id: &str) -> Result<PathBuf> {
        let dir = store.revision(id, HASH, false)?.unwrap();
        Ok(entries(&dir, COPIES)?.pop().unwrap())
    }

    fn catalog(store: &Store<'_>, replica: &str) -> Result<PathBuf> {
        Ok(store
            .directory("catalogs", false)?
            .unwrap()
            .join(store.catalog_name(replica)))
    }

    #[test]
    fn opaque_roundtrip_and_noop_keep_original_ciphertexts() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("carrier");
        let store = Store::new(&root, &KEY);
        assert!(store.catalogs()?.is_empty());
        assert!(store.read(NOTE, HASH)?.is_none());
        assert!(!store.has(NOTE, HASH)?);
        assert!(!root.exists());

        assert!(store.write(NOTE, HASH, TITLE)?);
        assert!(store.write_catalog(B, TITLE)?);
        assert!(store.write_catalog(A, b"old")?);
        assert!(store.write_catalog(A, b"new")?);
        assert!(store.has(NOTE, HASH)?);
        let paths = [object(&store, NOTE)?, catalog(&store, B)?];
        let sealed = [fs::read(&paths[0])?, fs::read(&paths[1])?];
        let reopened = Store::new(&root, &KEY);
        assert_eq!(
            reopened.catalogs()?,
            [(A.into(), b"new".to_vec()), (B.into(), TITLE.to_vec())]
        );
        assert_eq!(reopened.read(NOTE, HASH)?.as_deref(), Some(TITLE));
        assert!(!reopened.write(NOTE, HASH, TITLE)?);
        assert!(!reopened.write_catalog(B, TITLE)?);
        assert!(reopened.write(NOTE, HASH, b"different").is_err());
        for (path, bytes) in paths.iter().zip(sealed) {
            assert_eq!(fs::read(path)?, bytes);
            let relative = path.strip_prefix(&root)?.to_string_lossy();
            assert!(!relative.starts_with('.'));
            for secret in [NOTE.as_bytes(), B.as_bytes(), HASH.as_bytes(), TITLE] {
                for exposed in [bytes.as_slice(), relative.as_bytes()] {
                    assert!(!exposed.windows(secret.len()).any(|w| w == secret));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn offline_uploads_merge_by_filename_and_all_copies_must_agree() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let roots = [tmp.path().join("first"), tmp.path().join("second")];
        let first = Store::new(&roots[0], &KEY);
        let second = Store::new(&roots[1], &KEY);
        first.write(NOTE, HASH, TITLE)?;
        second.write(NOTE, HASH, TITLE)?;
        let one = object(&first, NOTE)?;
        let two = object(&second, NOTE)?;
        let merged = one.with_file_name(name(&two)?);
        assert_ne!(one, merged);
        fs::copy(two, &merged)?;
        assert_eq!(first.read(NOTE, HASH)?.as_deref(), Some(TITLE));
        assert!(!first.write(NOTE, HASH, TITLE)?);
        fs::write(&merged, seal(&KEY, &aad(&merged)?, b"conflict"))?;
        assert!(first.read(NOTE, HASH).is_err());
        assert!(first.write(NOTE, HASH, TITLE).is_err());
        Ok(())
    }

    #[test]
    fn misplaced_or_damaged_objects_and_catalogs_fail_closed() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let store = Store::new(tmp.path(), &KEY);
        store.write(A, HASH, TITLE)?;
        store.write(B, HASH, TITLE)?;
        let src = object(&store, A)?;
        let dst = object(&store, B)?;
        let bytes = fs::read(src)?;
        fs::write(&dst, &bytes)?;
        assert!(store.has(B, HASH)?); // Presence alone cannot establish integrity.
        assert!(store.read(B, HASH).is_err());
        assert!(store.write(B, HASH, TITLE).is_err());
        assert_eq!(fs::read(&dst)?, bytes);
        File::create(&dst)?.set_len((REVISION + OVERHEAD + 1) as u64)?;
        assert!(store.has(B, HASH).is_err());
        assert!(store.read(B, HASH).is_err());
        fs::write(&dst, b"short")?;
        assert!(store.read(B, HASH).is_err());

        store.write_catalog(A, TITLE)?;
        store.write_catalog(B, TITLE)?;
        let target = catalog(&store, B)?;
        fs::copy(catalog(&store, A)?, &target)?;
        assert!(store.catalogs().is_err());
        assert!(store.write_catalog(B, TITLE).is_err());
        // An authenticated sender must also match the path used to discover it.
        fs::write(&target, seal(&KEY, &aad(&target)?, A.as_bytes()))?;
        assert!(store.catalogs().is_err());
        assert!(store.write_catalog(B, TITLE).is_err());
        fs::write(&target, b"short")?;
        assert!(store.catalogs().is_err());
        assert!(store.write_catalog(B, TITLE).is_err());
        assert_eq!(fs::read(&target)?, b"short");
        Ok(())
    }

    #[test]
    fn a_second_carrier_can_supply_a_late_base_but_never_mask_damage() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let roots = [tmp.path().join("one"), tmp.path().join("two")];
        let stores = roots.each_ref().map(|root| Store::new(root, &KEY));
        let first = (0..2048)
            .map(|i| format!("sample {i}\n"))
            .collect::<String>();
        let next = format!("{first}added\n");
        let base = revision_hash(first.as_bytes());
        let tip = revision_hash(next.as_bytes());
        for s in &stores {
            s.write_version(NOTE, &base, first.as_bytes(), 1, None)?;
            s.write_version(NOTE, &tip, next.as_bytes(), 2, Some(&base))?;
        }
        let path = entries(&stores[0].revision(NOTE, &base, false)?.unwrap(), COPIES)?
            .pop()
            .unwrap();
        let mut sealed = fs::read(&path)?;
        fs::remove_file(&path)?;
        assert!(stores[0].read(NOTE, &tip).is_err());
        assert_eq!(
            stores[0].read_with_peers(NOTE, &tip, &stores)?.unwrap(),
            next.as_bytes()
        );
        sealed[OVERHEAD] ^= 1;
        fs::write(&path, sealed)?;
        assert!(stores[0].read_with_peers(NOTE, &tip, &stores).is_err());
        Ok(())
    }

    #[test]
    fn malformed_identities_cannot_create_slots() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let store = Store::new(tmp.path(), &KEY);
        for bad in ["", "../outside", "0123", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"] {
            assert!(store.write_catalog(bad, TITLE).is_err());
            assert!(store.write(bad, HASH, TITLE).is_err());
            assert!(store.read(NOTE, bad).is_err());
            assert!(store.has(bad, HASH).is_err());
        }
        assert!(store.write(NOTE, &HASH.to_uppercase(), TITLE).is_err());
        assert!(!store.namespace.exists());
        Ok(())
    }

    #[test]
    fn retirement_only_removes_this_keys_notes() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let old = Store::new(tmp.path(), &KEY);
        let new = Store::new(tmp.path(), &[2; KEY_LEN]);
        let unrelated = tmp.path().join("manifest.enc");
        fs::write(&unrelated, b"unrelated")?;
        old.write_catalog(A, TITLE)?;
        old.write(NOTE, HASH, TITLE)?;
        assert!(new.catalogs()?.is_empty());
        assert!(new.read(NOTE, HASH)?.is_none());
        new.write_catalog(A, TITLE)?;
        new.write(NOTE, HASH, TITLE)?;
        old.retire()?;
        old.retire()?;
        assert!(!old.namespace.exists());
        assert_eq!(new.read(NOTE, HASH)?.as_deref(), Some(TITLE));
        assert_eq!(new.catalogs()?, [(A.into(), TITLE.to_vec())]);
        assert_eq!(fs::read(unrelated)?, b"unrelated");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn links_at_each_level_are_rejected_even_when_dangling() -> Result<()> {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("carrier");
        let store = Store::new(&root, &KEY);
        store.write_catalog(A, TITLE)?;
        store.write(NOTE, HASH, TITLE)?;
        let object = object(&store, NOTE)?;
        let catalog = catalog(&store, A)?;
        let outside = tmp.path().join("outside");
        for p in [
            &root,
            &store.namespace,
            object.parent().unwrap(),
            &object,
            &catalog,
        ] {
            fs::rename(p, &outside)?;
            symlink(&outside, p)?;
            assert!(store.retire().is_err());
            if p == catalog || p == root || p == store.namespace {
                assert!(store.catalogs().is_err());
                assert!(store.write_catalog(A, b"changed").is_err());
            }
            if p != catalog {
                assert!(store.has(NOTE, HASH).is_err());
                assert!(store.read(NOTE, HASH).is_err());
                assert!(store.write(NOTE, HASH, TITLE).is_err());
            }
            fs::remove_file(p)?;
            fs::rename(&outside, p)?;
        }
        fs::remove_file(&object)?;
        symlink(&outside, object)?;
        assert!(store.write(NOTE, HASH, TITLE).is_err());
        assert!(!outside.exists());
        Ok(())
    }
}
