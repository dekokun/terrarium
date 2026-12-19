//! Linux dirfd-pinned, flock-serialized checkpoint storage. No engine semantics live here.
//!
//! Layout (all files 0600, new world directories 0700):
//! - `terrarium-store.json`: format marker and storage schema version.
//! - `gen-NNNNNNNNNNNNNNNNNNNN.json`: immutable versioned generic payload envelope.
//! - matching `.sha256`: immutable manifest with generation, filename, byte length and
//!   SHA-256 of the entire exact envelope bytes, including envelope header and payload.
//! - `head.json`: atomically replaced copy of the current generation's manifest.
//! - `.tmp-PID-NONCE`: unpublished files, safely removed on subsequent commit/recovery.
//!
//! The head is the commit point; complete but unreferenced generations are recovery
//! candidates, never automatic load fallbacks. A normal commit continues the verified
//! head and discards newer crash orphans; only explicit recovery can adopt an orphan.
//! Retention is 2..=32 generations; scans stop at 256 entries and envelope reads/writes
//! at 512MiB, with metadata capped at 4096 bytes. Oversized corrupt generations may
//! be skipped during explicit recovery without reading their bodies.
//!
//! Requires Linux renameat2 and a filesystem/device honoring flock, atomic rename,
//! file fsync and directory fsync. SIGKILL tests are not a power-loss hardware test.
//! An I/O error after head replacement can have an indeterminate commit outcome:
//! callers must reload/verify rather than assume the old generation remains current.
//! Retention never removes the newly published head. Any candidate validation error
//! aborts pruning without deleting generations (including on confirmed corruption).
//! Such a commit reports the published generation and incomplete cleanup as an error;
//! retention may temporarily exceed `keep`. There is no automatic rollback/reseed.
//! SHA-256 detects damage, not malicious edits by the same UID. Paths are pinned and
//! symlinks/hardlinks refused; this is not protection against a hostile account/root.
//! Storage validates only its envelope; engine compatibility is the caller's duty.
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering};

const MARKER: &str = "terrarium-store.json";
const HEAD: &str = "head.json";
const MAGIC: &str = "terrarium-native-store";
const VERSION: u32 = 1;
const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;
static NONCE: AtomicU64 = AtomicU64::new(0);

type Result<T> = std::result::Result<T, String>;
fn io(context: &str, err: impl std::fmt::Display) -> String {
    format!("{context}: {err}")
}
fn c(s: &str) -> Result<CString> {
    CString::new(s).map_err(|_| "NUL in filename".into())
}
fn last(context: &str) -> String {
    io(context, std::io::Error::last_os_error())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    format: String,
    version: u32,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u32,
    generation: u64,
    payload: Value,
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    generation: u64,
    file: String,
    bytes: u64,
    sha256: String,
}

#[derive(Serialize)]
struct BorrowedEnvelope<'a> {
    version: u32,
    generation: u64,
    payload: &'a Value,
}

fn encode_checkpoint(generation: u64, payload: &Value, limit: u64) -> Result<Vec<u8>> {
    struct BoundedBytes {
        bytes: Vec<u8>,
        limit: u64,
    }
    impl Write for BoundedBytes {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() as u64 > self.limit.saturating_sub(self.bytes.len() as u64) {
                return Err(std::io::Error::other(
                    "checkpoint size limit exceeded (maximum 512MiB)",
                ));
            }
            if self.bytes.capacity() - self.bytes.len() < bytes.len() {
                let needed = self.bytes.len() + bytes.len();
                let capacity = needed
                    .max(self.bytes.capacity().saturating_mul(2))
                    .min(self.limit as usize);
                self.bytes
                    .try_reserve_exact(capacity - self.bytes.len())
                    .map_err(std::io::Error::other)?;
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut out = BoundedBytes {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(
        &mut out,
        &BorrowedEnvelope {
            version: VERSION,
            generation,
            payload,
        },
    )
    .map_err(|e| io("encode checkpoint", e))?;
    Ok(out.bytes)
}

pub struct Store {
    dir: File,
    write: bool,
}
impl Drop for Store {
    fn drop(&mut self) {
        // CLOEXEC closes after exec, not at fork. Explicit unlock prevents a transient
        // unrelated fork child from prolonging this Store's lock after Store drop.
        let _ = FileExt::unlock(&self.dir);
    }
}

// Each component is opened without following links. All subsequent operations are relative
// to this pinned descriptor, including scans, renames, unlink and directory fsync.
fn open_directory(path: &Path, create: bool) -> Result<File> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| io("current directory", e))?
            .join(path)
    };
    let mut parts = Vec::new();
    for p in absolute.components() {
        match p {
            Component::RootDir => (),
            Component::Normal(s) => parts.push(s.to_str().ok_or("non-UTF8 path")?.to_owned()),
            _ => return Err("unsafe path component (dot/parent/prefix)".into()),
        }
    }
    if parts.is_empty() {
        return Err("world path must not be filesystem root".into());
    }
    let fd = unsafe {
        libc::open(
            c("/")?.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(last("open root directory"));
    }
    let mut dir = unsafe { File::from_raw_fd(fd) };
    for (i, part) in parts.iter().enumerate() {
        let name = c(part)?;
        if create && i + 1 == parts.len() {
            let rc = unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o700) };
            if rc != 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST) {
                return Err(last("create world directory"));
            }
            if rc == 0 {
                dir.sync_all().map_err(|e| io("sync parent directory", e))?;
            }
        }
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(last("open world path (symlinks refused)"));
        }
        dir = unsafe { File::from_raw_fd(fd) };
    }
    let meta = dir.metadata().map_err(|e| io("world metadata", e))?;
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
        return Err(
            "world directory must be owned by current user and not group/world writable".into(),
        );
    }
    Ok(dir)
}
fn gen_name(g: u64) -> String {
    format!("gen-{g:020}.json")
}
fn sum_name(g: u64) -> String {
    format!("gen-{g:020}.sha256")
}
fn generation(name: &str) -> Option<u64> {
    let body = name
        .strip_prefix("gen-")?
        .strip_suffix(".json")
        .or_else(|| name.strip_prefix("gen-")?.strip_suffix(".sha256"))?;
    if body.len() != 20 || !body.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let g = body.parse::<u64>().ok()?;
    (g > 0).then_some(g)
}
fn temporary(name: &str) -> bool {
    name.strip_prefix(".tmp-").is_some_and(|s| {
        !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_digit() || b == b'-')
    })
}
impl Store {
    pub fn create(path: &Path) -> Result<Self> {
        let store = Self {
            dir: open_directory(path, true)?,
            write: true,
        };
        store.lock()?;
        if !store.names()?.is_empty() {
            return Err("create refuses preexisting nonempty directory".into());
        }
        let marker = serde_json::to_vec(&Marker {
            format: MAGIC.into(),
            version: VERSION,
        })
        .map_err(|e| io("encode marker", e))?;
        store.new_file(MARKER, &marker)?;
        store.sync()?;
        Ok(store)
    }
    pub fn open(path: &Path, write: bool) -> Result<Self> {
        let store = Self {
            dir: open_directory(path, false)?,
            write,
        };
        store.lock()?;
        let m: Marker = serde_json::from_slice(&store.read(MARKER, 4096)?)
            .map_err(|e| io("invalid store marker", e))?;
        if m.version != VERSION || m.format != MAGIC {
            return Err("incompatible store marker/version".into());
        }
        store.checked_names()?;
        Ok(store)
    }
    fn lock(&self) -> Result<()> {
        let result = if self.write {
            self.dir.try_lock_exclusive()
        } else {
            FileExt::try_lock_shared(&self.dir)
        };
        result.map_err(|e| io("world lock busy or unavailable", e))
    }
    fn writable(&self) -> Result<()> {
        if self.write {
            Ok(())
        } else {
            Err("store is read-only; exclusive writer required".into())
        }
    }
    fn sync(&self) -> Result<()> {
        self.dir
            .sync_all()
            .map_err(|e| io("fsync world directory", e))
    }
    fn names(&self) -> Result<Vec<String>> {
        // openat(".") makes a new directory stream, unlike dup's shared seek offset.
        let fd = unsafe {
            libc::openat(
                self.dir.as_raw_fd(),
                c(".")?.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(last("open directory scan"));
        }
        let dp = unsafe { libc::fdopendir(fd) };
        if dp.is_null() {
            unsafe {
                libc::close(fd);
            }
            return Err(last("directory scan"));
        }
        let result = (|| {
            let mut names = Vec::new();
            loop {
                unsafe {
                    *libc::__errno_location() = 0;
                }
                let ent = unsafe { libc::readdir(dp) };
                if ent.is_null() {
                    if std::io::Error::last_os_error().raw_os_error() != Some(0) {
                        return Err(last("read directory"));
                    }
                    break;
                }
                let s = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) }
                    .to_str()
                    .map_err(|_| "non-UTF8 world entry")?;
                if s == "." || s == ".." {
                    continue;
                }
                if names.len() >= MAX_ENTRIES {
                    return Err("world directory scan limit exceeded (256 entries)".into());
                }
                names.push(s.to_owned());
            }
            names.sort();
            Ok(names)
        })();
        unsafe {
            libc::closedir(dp);
        }
        result
    }
    fn checked_names(&self) -> Result<Vec<String>> {
        let names = self.names()?;
        for name in &names {
            if name != MARKER && name != HEAD && generation(name).is_none() && !temporary(name) {
                return Err(format!("unrelated or invalid world entry: {name}"));
            }
            // Inspect type/link ownership here; bounded reads validate lengths per file.
            // An oversized damaged generation must remain recoverable from an older one.
            self.open_file(name, false)?;
        }
        Ok(names)
    }
    fn open_file(&self, name: &str, new: bool) -> Result<File> {
        let mut flags = libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
        flags |= if new {
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL
        } else {
            libc::O_RDONLY
        };
        let fd = unsafe { libc::openat(self.dir.as_raw_fd(), c(name)?.as_ptr(), flags, 0o600) };
        if fd < 0 {
            return Err(last(&format!("open {name} (links refused)")));
        }
        let f = unsafe { File::from_raw_fd(fd) };
        let m = f.metadata().map_err(|e| io("file metadata", e))?;
        if !m.is_file() || m.nlink() != 1 || m.uid() != unsafe { libc::geteuid() } {
            return Err(format!(
                "unsafe nonregular, linked, or foreign file: {name}"
            ));
        }
        Ok(f)
    }
    fn read(&self, name: &str, limit: u64) -> Result<Vec<u8>> {
        let f = self.open_file(name, false)?;
        if f.metadata().map_err(|e| io("file size", e))?.len() > limit {
            return Err(format!("file size limit exceeded: {name}"));
        }
        let mut bytes = Vec::new();
        f.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| io("read checkpoint", e))?;
        if bytes.len() as u64 > limit {
            return Err(format!("file size limit exceeded: {name}"));
        }
        Ok(bytes)
    }
    fn new_file(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let mut file = self.open_file(name, true)?;
        let half = bytes.len() / 2;
        file.write_all(&bytes[..half])
            .map_err(|e| io("write checkpoint first half", e))?;
        phase("file_half_written");
        file.write_all(&bytes[half..])
            .map_err(|e| io("write checkpoint second half", e))?;
        phase("file_written");
        file.sync_all().map_err(|e| io("fsync checkpoint", e))?;
        Ok(())
    }
    fn rename(&self, old: &str, new: &str, replace: bool) -> Result<()> {
        // Rust's bundled static musl does not export renameat2; invoke the Linux
        // syscall directly so RENAME_NOREPLACE remains atomic on both libc targets.
        let rc = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                self.dir.as_raw_fd(),
                c(old)?.as_ptr(),
                self.dir.as_raw_fd(),
                c(new)?.as_ptr(),
                if replace { 0 } else { libc::RENAME_NOREPLACE },
            )
        };
        if rc != 0 {
            Err(last("atomic checkpoint rename"))
        } else {
            Ok(())
        }
    }
    fn unlink(&self, name: &str) -> Result<()> {
        if unsafe { libc::unlinkat(self.dir.as_raw_fd(), c(name)?.as_ptr(), 0) } != 0 {
            return Err(last("remove stale checkpoint"));
        }
        Ok(())
    }
    fn temp(&self) -> String {
        format!(
            ".tmp-{}-{}",
            std::process::id(),
            NONCE.fetch_add(1, Ordering::Relaxed)
        )
    }
    fn publish(&self, name: &str, bytes: &[u8], replace: bool) -> Result<()> {
        let tmp = self.temp();
        self.new_file(&tmp, bytes)?;
        self.rename(&tmp, name, replace)
    }
    fn manifest(&self) -> Result<Manifest> {
        let m: Manifest = serde_json::from_slice(&self.read(HEAD, 4096)?)
            .map_err(|e| io("invalid head manifest", e))?;
        self.check_manifest(&m)?;
        Ok(m)
    }
    fn check_manifest(&self, m: &Manifest) -> Result<()> {
        if m.version != VERSION {
            return Err("incompatible manifest version".into());
        }
        if m.generation == 0
            || m.file != gen_name(m.generation)
            || m.bytes > MAX_FILE
            || m.sha256.len() != 64
            || !m
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("invalid manifest filename/generation/size/SHA-256".into());
        }
        Ok(())
    }
    fn validate(&self, m: &Manifest) -> Result<Value> {
        self.check_manifest(m)?;
        let bytes = self.read(&m.file, MAX_FILE)?;
        if bytes.len() as u64 != m.bytes || format!("{:x}", Sha256::digest(&bytes)) != m.sha256 {
            return Err(format!("checkpoint checksum/size mismatch: {}", m.file));
        }
        let env: Envelope =
            serde_json::from_slice(&bytes).map_err(|e| io("invalid checkpoint envelope", e))?;
        if env.version != VERSION || env.generation != m.generation {
            return Err("incompatible checkpoint version or generation mismatch".into());
        }
        Ok(env.payload)
    }
    fn valid_retention_checkpoint(&self, m: &Manifest) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Header {
            version: u32,
            generation: u64,
            #[serde(rename = "payload")]
            _payload: serde::de::IgnoredAny,
        }
        self.check_manifest(m)?;
        let bytes = self.read(&m.file, MAX_FILE)?;
        if bytes.len() as u64 != m.bytes || format!("{:x}", Sha256::digest(&bytes)) != m.sha256 {
            return Err("checkpoint checksum/size mismatch".into());
        }
        let h: Header =
            serde_json::from_slice(&bytes).map_err(|e| io("invalid retained checkpoint", e))?;
        if h.version != VERSION || h.generation != m.generation {
            return Err("incompatible retained checkpoint".into());
        }
        Ok(())
    }
    fn generation_manifest(&self, g: u64) -> Result<Manifest> {
        let m: Manifest = serde_json::from_slice(&self.read(&sum_name(g), 4096)?)
            .map_err(|e| io("invalid generation checksum metadata", e))?;
        if m.generation != g {
            return Err("checksum generation mismatch".into());
        }
        self.check_manifest(&m)?;
        Ok(m)
    }
    pub fn load(&self) -> Result<(u64, Value)> {
        let m = self.manifest()?;
        let saved = self.generation_manifest(m.generation)?;
        if saved != m {
            return Err("head and generation checksum metadata disagree".into());
        }
        Ok((m.generation, self.validate(&m)?))
    }
    pub fn commit(&mut self, payload: &Value, keep: usize) -> Result<u64> {
        self.writable()?;
        if !(2..=32).contains(&keep) {
            return Err("keep must be between 2 and 32 generations".into());
        }
        let names = self.checked_names()?;
        let current = if names.iter().any(|s| s == HEAD) {
            let m = self.manifest()?;
            if self.generation_manifest(m.generation)? != m {
                return Err("head and generation checksum metadata disagree".into());
            }
            self.valid_retention_checkpoint(&m)?;
            Some(m.generation)
        } else if names.iter().any(|n| generation(n).is_some()) {
            return Err("missing head with existing generations: explicit recover required".into());
        } else {
            None
        };
        let g = names
            .iter()
            .filter_map(|s| generation(s))
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("generation counter overflow")?;
        let bytes = encode_checkpoint(g, payload, MAX_FILE)?;
        // A normal commit explicitly continues the verified head, not an uncommitted
        // future orphan. Remove future crash artifacts before writing another one so
        // repeated SIGKILLs cannot grow the directory until it becomes unopenable.
        // Choose g above *all* observed names first: generations are never overwritten.
        for n in names.iter().filter(|n| {
            temporary(n) || generation(n).is_some_and(|g| current.is_some_and(|head| g > head))
        }) {
            self.unlink(n)?;
        }
        self.sync()?;
        let tmp = self.temp();
        self.new_file(&tmp, &bytes)?;
        phase("checkpoint_synced");
        self.rename(&tmp, &gen_name(g), false)?;
        phase("checkpoint_published");
        let m = Manifest {
            version: VERSION,
            generation: g,
            file: gen_name(g),
            bytes: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(&bytes)),
        };
        let meta = serde_json::to_vec(&m).map_err(|e| io("encode manifest", e))?;
        self.publish(&sum_name(g), &meta, false)?;
        self.sync()?;
        phase("generation_synced");
        let tmp = self.temp();
        self.new_file(&tmp, &meta)?;
        phase("head_synced");
        self.rename(&tmp, HEAD, true)?;
        phase("head_renamed");
        self.sync()?;
        phase("head_directory_synced");
        self.prune_retention(g, keep, |g| {
            self.generation_manifest(g)
                .and_then(|m| self.valid_retention_checkpoint(&m))
        })
        .map_err(|e| format!("generation {g} published; retention cleanup incomplete: {e}"))?;
        Ok(g)
    }
    fn prune_retention<F>(&self, head: u64, keep: usize, mut validate: F) -> Result<()>
    where
        F: FnMut(u64) -> Result<()>,
    {
        let mut gens: Vec<u64> = self
            .checked_names()?
            .iter()
            .filter_map(|n| generation(n))
            .collect();
        gens.sort_unstable();
        gens.dedup();
        // Plan completely before unlinking anything. Validation errors include uncertain
        // I/O, not just corruption; preserve every candidate and report cleanup failure.
        let mut complete: Vec<u64> = gens
            .iter()
            .copied()
            .map(|g| {
                // HEAD was just written and fsynced. Retain it unconditionally; a
                // redundant read must never make the published checkpoint disposable.
                if g != head {
                    validate(g).map_err(|e| {
                        format!("retention cleanup stopped before pruning: generation {g}: {e}")
                    })?;
                }
                Ok(g)
            })
            .collect::<Result<_>>()?;
        complete.sort_unstable_by(|a, b| b.cmp(a));
        complete.truncate(keep);
        let names = self.names()?;
        for old in gens
            .into_iter()
            .filter(|g| *g != head && !complete.contains(g))
        {
            for n in [gen_name(old), sum_name(old)] {
                if names.contains(&n) {
                    self.unlink(&n)?;
                }
            }
        }
        self.sync()?;
        Ok(())
    }
    pub fn verify(&self) -> Result<Value> {
        let names = self.checked_names()?;
        let mut gens: Vec<u64> = names.iter().filter_map(|n| generation(n)).collect();
        gens.sort_unstable();
        gens.dedup();
        let mut valid = Vec::new();
        let mut invalid = Vec::new();
        for g in gens {
            match self.generation_manifest(g).and_then(|m| self.validate(&m)) {
                Ok(_) => valid.push(g),
                Err(e) => invalid.push(json!({"generation":g,"error":e})),
            }
        }
        let current = self.load();
        Ok(
            json!({"ok":current.is_ok() && invalid.is_empty(),"currentGeneration":current.as_ref().ok().map(|x|x.0),"currentError":current.err(),"validGenerations":valid,"invalidGenerations":invalid,"temporaryFiles":names.iter().filter(|n|temporary(n)).count()}),
        )
    }
    pub fn recover(&mut self) -> Result<Value> {
        self.recover_validated(|_| Ok(()))
    }
    /// Validate host payload semantics before publishing a recovery head.
    pub fn recover_validated<F>(&mut self, mut validator: F) -> Result<Value>
    where
        F: FnMut(Value) -> Result<()>,
    {
        self.writable()?;
        let names = self.checked_names()?;
        let previous = self.manifest().ok().map(|m| m.generation);
        let mut gens: Vec<u64> = names.iter().filter_map(|n| generation(n)).collect();
        gens.sort_unstable();
        gens.dedup();
        let mut rejected = Vec::new();
        for g in gens.into_iter().rev() {
            let candidate = self.generation_manifest(g).and_then(|m| {
                let payload = self.validate(&m)?;
                validator(payload)?;
                Ok(m)
            });
            match candidate {
                Err(e) => rejected.push(json!({"generation":g,"error":e})),
                Ok(m) => {
                    for n in names.iter().filter(|n| temporary(n)) {
                        self.unlink(n)?;
                    }
                    self.publish(
                        HEAD,
                        &serde_json::to_vec(&m).map_err(|e| io("encode recovery head", e))?,
                        true,
                    )?;
                    self.sync()?;
                    return Ok(
                        json!({"recovered":true,"generation":g,"previousGeneration":previous,"rollback":previous.is_some_and(|p|g<p),"gap":previous.map(|p|p.abs_diff(g)),"rejectedGenerations":rejected}),
                    );
                }
            }
        }
        Err("no complete checksum-valid compatible generation; recovery refused".into())
    }
}

#[cfg(test)]
fn phase(name: &str) {
    if std::env::var("TERRARIUM_STORAGE_CRASH_PHASE")
        .ok()
        .as_deref()
        == Some(name)
    {
        unsafe {
            libc::raise(libc::SIGKILL);
        }
    }
}

#[cfg(test)]
mod retention_tests {
    use super::*;

    #[test]
    fn retention_does_not_revalidate_or_prune_published_head() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("world");
        let mut store = Store::create(&p).unwrap();
        for g in 1..=4 {
            store.commit(&json!({"generation": g}), 4).unwrap();
        }
        let mut checked = Vec::new();
        let result = store.prune_retention(4, 2, |g| {
            checked.push(g);
            if g == 4 {
                return Err(io(
                    "read checkpoint",
                    std::io::Error::from_raw_os_error(libc::EIO),
                ));
            }
            store
                .generation_manifest(g)
                .and_then(|m| store.valid_retention_checkpoint(&m))
        });
        assert!(
            !checked.contains(&4),
            "published HEAD must not depend on a second validation"
        );
        result.unwrap();
        assert_eq!(store.load().unwrap(), (4, json!({"generation": 4})));
        for g in 1..=4 {
            for name in [gen_name(g), sum_name(g)] {
                assert_eq!(p.join(name).exists(), g >= 3);
            }
        }
    }

    #[test]
    fn retention_io_uncertainty_preserves_all_generations() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("world");
        let mut store = Store::create(&p).unwrap();
        for g in 1..=4 {
            store.commit(&json!({"generation": g}), 4).unwrap();
        }
        let names = store.names().unwrap();
        let mut failed = false;
        // Use the actual validation/prune seam: every generation is genuinely valid,
        // but generation 2's read is temporarily unavailable during cleanup planning.
        let result = store.prune_retention(4, 2, |g| {
            if g == 2 {
                failed = true;
                return Err(io(
                    "read checkpoint",
                    std::io::Error::from_raw_os_error(libc::EIO),
                ));
            }
            store
                .generation_manifest(g)
                .and_then(|m| store.valid_retention_checkpoint(&m))
        });
        assert!(failed, "the transient validation error must be exercised");
        assert_eq!(
            store.names().unwrap(),
            names,
            "uncertain cleanup must not unlink any generation"
        );
        assert_eq!(store.load().unwrap(), (4, json!({"generation": 4})));
        let error = result.unwrap_err();
        assert!(error.contains("retention cleanup"), "{error}");
        assert!(error.contains("generation 2"), "{error}");
        assert!(error.contains("Input/output error"), "{error}");
    }
}

#[cfg(test)]
mod encoding_tests {
    use super::*;
    #[test]
    fn encoding_is_bounded_before_an_oversized_allocation() {
        let payload = json!({"state":"x".repeat(4096)});
        assert!(
            encode_checkpoint(1, &payload, 64)
                .unwrap_err()
                .contains("size limit")
        );
        let bytes = encode_checkpoint(1, &payload, 8192).unwrap();
        let envelope: Envelope = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(envelope.payload, payload);
        assert!(encode_checkpoint(1, &payload, bytes.len() as u64 - 1).is_err());
        assert_eq!(
            encode_checkpoint(1, &payload, bytes.len() as u64).unwrap(),
            bytes
        );
    }
}
#[cfg(not(test))]
fn phase(_: &str) {}
