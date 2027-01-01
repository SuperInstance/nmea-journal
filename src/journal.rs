//! Single-writer append-only journal (JSONL) with crash recovery.
//!
//! Protocol (ported from the `nmea-quilt-cell` Python cell and held to the
//! same contract):
//!
//! - Exactly one process ever appends (the gateway). Readers only read,
//!   lock-free: they never take a lock and never block the writer.
//! - One event per line, canonical JSON, flushed on append.
//! - `seq` is contiguous; the application layer typically also records a
//!   `pos` field (input byte offset covered by the event) so a restart can
//!   resume without data loss, duplication, or seq gaps.
//! - A torn final line (crash mid-write) is healed by truncation on the
//!   writer's next startup. Readers simply stop at a torn tail.
//!
//! Anything other than a torn tail — a seq gap, a bad complete line — is
//! [`JournalError::Corrupt`]: the writer refuses to continue rather than
//! silently destroy data.
//!
//! # Canonical form
//!
//! [`dump_event`] serializes with sorted keys and compact separators (sorted
//! unless another crate in the build turns on serde_json's `preserve_order`).
//! Replaying a journal written by this crate and re-dumping every event
//! reproduces the file byte-for-byte. It is close to, but not the same bytes
//! as, Python's `json.dumps`, which escapes non-ASCII text and writes some
//! numbers differently.

use std::error::Error;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Result alias for journal operations that can hit corruption.
pub type Result<T> = std::result::Result<T, JournalError>;

/// Errors from journal operations.
#[derive(Debug)]
pub enum JournalError {
    /// An underlying I/O error, with the journal path for context.
    Io {
        /// The journal path being operated on.
        path: PathBuf,
        /// The underlying I/O error.
        source: io::Error,
    },
    /// The journal has a seq gap or mid-file corruption. The writer refuses
    /// to start rather than silently destroy data; a human must inspect.
    Corrupt {
        /// The journal path.
        path: PathBuf,
        /// The integrity scan that detected the problem.
        scan: Scan,
    },
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalError::Io { path, source } => {
                write!(f, "journal I/O error on {}: {}", path.display(), source)
            }
            JournalError::Corrupt { path, scan } => write!(
                f,
                "journal {}: gap/corruption (scan: {:?})",
                path.display(),
                scan
            ),
        }
    }
}

impl Error for JournalError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            JournalError::Io { source, .. } => Some(source),
            JournalError::Corrupt { .. } => None,
        }
    }
}

fn io_err(path: &Path, e: io::Error) -> JournalError {
    JournalError::Io {
        path: path.to_path_buf(),
        source: e,
    }
}

/// Canonical serialization of one event: JSON with sorted keys, compact
/// separators (`","` / `":"`), trailing `\n`.
///
/// Serializing a [`serde_json::Value`] cannot fail (JSON value trees always
/// map back to valid JSON), hence no `Result`.
pub fn dump_event(ev: &Value) -> Vec<u8> {
    let mut s = serde_json::to_string(ev).expect("serializing a serde_json::Value cannot fail");
    s.push('\n');
    s.into_bytes()
}

/// Read-only integrity scan. Memory O(line); never blocks anyone, never
/// takes a lock. `valid_bytes` counts every fully valid line *including*
/// its trailing newline — it is the truncate target for torn-tail healing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    /// The file exists at all.
    pub exists: bool,
    /// Bytes of valid, contiguous, correctly-sequenced events (with newlines).
    pub valid_bytes: u64,
    /// Number of valid events.
    pub events: u64,
    /// Last valid `seq` (None if no valid events yet).
    pub last_seq: Option<u64>,
    /// The final line has no trailing newline: a crash-torn tail.
    pub tail_partial: bool,
    /// A complete line that is not valid JSON. Real corruption.
    pub bad_complete_line: bool,
    /// `seq` missing, not a non-negative integer, or not contiguous +1.
    pub seq_gap: bool,
}

impl Scan {
    /// True when the file is fully valid: exists, no torn tail, no gaps.
    pub fn is_clean(&self) -> bool {
        self.exists && !self.tail_partial && !self.bad_complete_line && !self.seq_gap
    }
}

/// Scan a journal without modifying it. A missing file scans as a valid,
/// empty journal (the writer will create it on open).
pub fn scan(path: &Path) -> io::Result<Scan> {
    let mut sc = Scan {
        exists: path.exists(),
        ..Scan::default()
    };
    if !sc.exists {
        return Ok(sc);
    }
    let mut reader = BufReader::new(File::open(path)?);
    let mut last_seq: Option<u64> = None;
    let mut n: u64 = 0;
    let mut cur: u64 = 0;
    let mut line: Vec<u8> = Vec::new();
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line)?;
        if read == 0 {
            break; // EOF
        }
        if line.last() != Some(&b'\n') {
            sc.tail_partial = true;
            break;
        }
        let ev: Value = match serde_json::from_slice(&line) {
            Ok(v) => v,
            Err(_) => {
                sc.bad_complete_line = true;
                break;
            }
        };
        match ev.get("seq") {
            None => {
                sc.bad_complete_line = true; // matches Python's KeyError path
                break;
            }
            Some(v) => match v.as_u64() {
                // From 0, so lost leading lines are a gap too.
                Some(s) if s == n && s < u64::MAX => {
                    last_seq = Some(s);
                    n += 1;
                    cur += line.len() as u64;
                }
                _ => {
                    sc.seq_gap = true; // non-integer, negative, or a real gap
                    break;
                }
            },
        }
    }
    sc.valid_bytes = cur;
    sc.events = n;
    sc.last_seq = last_seq;
    Ok(sc)
}

/// Lock-free reader over every complete, parseable event. Stops at a torn
/// tail (a consistent prefix — readers never block on the writer) and stops
/// at the first corrupt line; use [`scan`] to tell those apart.
///
/// A missing file yields an empty reader, matching the Python cell.
pub struct EventReader {
    inner: Option<BufReader<File>>,
    line: String,
}

impl Iterator for EventReader {
    type Item = Value;

    fn next(&mut self) -> Option<Value> {
        // Loop is load-bearing: `continue` after a mid-stream hiccup retries
        // the read; `return None` at EOF / torn tail / parse error stops.
        #[allow(clippy::never_loop)]
        loop {
            let reader = self.inner.as_mut()?;
            self.line.clear();
            match reader.read_line(&mut self.line) {
                Ok(0) => return None, // EOF
                Ok(_) => {}
                Err(_) => {
                    // Torn UTF-8 tail or mid-stream I/O error: stop, like the
                    // Python reader. `scan()` is the tool that surfaces why.
                    self.inner = None;
                    return None;
                }
            }
            if !self.line.ends_with('\n') {
                return None; // torn tail: consistent prefix, never blocks
            }
            match serde_json::from_str::<Value>(&self.line) {
                Ok(v) => return Some(v),
                Err(_) => return None,
            }
        }
    }
}

/// Open a journal for lock-free iteration. Never takes a lock; never blocks
/// a concurrent writer. Missing file => empty iterator.
pub fn iter_events(path: &Path) -> io::Result<EventReader> {
    match File::open(path) {
        Ok(f) => Ok(EventReader {
            inner: Some(BufReader::new(f)),
            line: String::new(),
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(EventReader {
            inner: None,
            line: String::new(),
        }),
        Err(e) => Err(e),
    }
}

/// The last complete, parseable event in the journal (None if empty/missing).
pub fn read_last_event(path: &Path) -> io::Result<Option<Value>> {
    let mut last = None;
    for ev in iter_events(path)? {
        last = Some(ev);
    }
    Ok(last)
}

/// Result of a writer-startup [`recover`].
#[derive(Debug, Clone, PartialEq)]
pub struct Recovery {
    /// The integrity scan used to make the decision.
    pub scan: Scan,
    /// How many torn-tail bytes were truncated to heal the journal.
    pub truncated_bytes: u64,
    /// File size before healing.
    pub size_before: u64,
    /// The last valid event (the resume point), if any.
    pub last_event: Option<Value>,
}

/// Writer-startup recovery: heal a torn tail by truncation, refuse real
/// corruption. Exactly what [`Writer::open`] runs before appending; safe to
/// call yourself first when you want the [`Recovery`] report (it is
/// idempotent — a second call truncates nothing).
///
/// # Errors
///
/// [`JournalError::Corrupt`] on a seq gap or bad complete line. Data is never
/// destroyed silently.
///
/// # Example
///
/// ```
/// use std::io::Write;
/// use nmea_journal::journal;
///
/// let dir = std::env::temp_dir().join(format!(
///     "nmea-journal-recover-doctest-{}",
///     std::process::id()
/// ));
/// std::fs::create_dir_all(&dir).unwrap();
/// let path = dir.join("journal.jsonl");
///
/// let mut f = std::fs::File::create(&path).unwrap();
/// f.write_all(b"{\"pos\":10,\"seq\":0}\n{\"pos\":20,\"seq\":1}\n").unwrap();
/// let torn: &[u8] = b"{\"seq\":2,\"tor:"; // crash mid-write: no newline
/// f.write_all(torn).unwrap();
/// drop(f);
///
/// let sc = journal::scan(&path).unwrap();
/// assert!(sc.tail_partial);
/// assert_eq!(sc.events, 2);
///
/// let rec = journal::recover(&path).unwrap();
/// assert_eq!(rec.truncated_bytes, torn.len() as u64);
/// assert_eq!(rec.scan.last_seq, Some(1));
/// assert_eq!(rec.last_event.unwrap()["pos"], 20);
///
/// // After healing the scan is clean and the file is exactly `valid_bytes`.
/// assert!(journal::scan(&path).unwrap().is_clean());
/// assert_eq!(std::fs::metadata(&path).unwrap().len(), rec.scan.valid_bytes);
///
/// std::fs::remove_dir_all(&dir).ok();
/// ```
pub fn recover(path: &Path) -> Result<Recovery> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let sc = scan(path).map_err(|e| io_err(path, e))?;
    if sc.seq_gap || sc.bad_complete_line {
        return Err(JournalError::Corrupt {
            path: path.to_path_buf(),
            scan: sc,
        });
    }
    let truncated = size - sc.valid_bytes;
    if truncated > 0 {
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| io_err(path, e))?;
        f.set_len(sc.valid_bytes).map_err(|e| io_err(path, e))?;
    }
    let last_event = if sc.events > 0 {
        read_last_event(path).map_err(|e| io_err(path, e))?
    } else {
        None
    };
    Ok(Recovery {
        scan: sc,
        truncated_bytes: truncated,
        size_before: size,
        last_event,
    })
}

/// The single writer. Keep exactly one live `Writer` per journal: this is
/// your part of the contract, no lock enforces it.
///
/// [`Writer::open`] runs [`recover`]: a torn tail from a killed process is
/// healed, and real corruption is refused. The writer then stamps a
/// monotonically increasing `seq` (contiguous from 0 on a fresh journal)
/// into every appended event.
///
/// Durability: every append is flushed to the OS before returning, which
/// survives a process kill. With `fsync` enabled it also survives power
/// loss, at a per-event cost. Readers stay lock-free the whole time.
#[derive(Debug)]
pub struct Writer {
    file: File,
    path: PathBuf,
    next_seq: u64,
    fsync: bool,
    failed: bool,
}

impl Writer {
    /// Open (creating if needed) with flush-per-append durability.
    ///
    /// # Errors
    ///
    /// [`JournalError::Corrupt`] if the journal has a seq gap or mid-file
    /// corruption. Never silently destroys data.
    pub fn open(path: &Path) -> Result<Writer> {
        Writer::open_with(path, false)
    }

    /// Open with explicit durability control: `fsync = true` calls
    /// `sync_all()` after every append (power-loss durability, not just
    /// process-kill durability).
    pub fn open_with(path: &Path, fsync: bool) -> Result<Writer> {
        let rec = recover(path)?;
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .map_err(|e| io_err(path, e))?;
        Ok(Writer {
            file,
            path: path.to_path_buf(),
            next_seq: rec.scan.last_seq.map_or(0, |l| l + 1),
            fsync,
            failed: false,
        })
    }

    /// The `seq` the next [`Writer::append`] will stamp.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// The journal path this writer appends to.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether per-append `fsync` is enabled.
    pub fn fsync_enabled(&self) -> bool {
        self.fsync
    }

    /// Toggle per-append `fsync` at runtime.
    pub fn set_fsync(&mut self, on: bool) {
        self.fsync = on;
    }

    /// Append one event. `seq` is stamped into the event (replacing any
    /// existing `seq` field), the event is written canonically and flushed.
    /// Returns the assigned `seq`.
    ///
    /// The monotonic-seq invariant makes this the only way to write: the
    /// journal cannot develop a seq gap through this API.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for an event that could not be read back (nested too
    /// deeply); nothing is written. After a failed write or sync the file may
    /// end in part of a line, so this writer refuses further appends: open a
    /// new one, which heals the tail.
    pub fn append(&mut self, event: &Map<String, Value>) -> io::Result<u64> {
        if self.failed {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "an earlier write failed; reopen the journal",
            ));
        }
        let mut ev = event.clone();
        ev.insert("seq".to_string(), Value::from(self.next_seq));
        let bytes = dump_event(&Value::Object(ev));
        if let Err(e) = serde_json::from_slice::<Value>(&bytes) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, e));
        }
        let written = self
            .file
            .write_all(&bytes)
            .and_then(|()| self.file.flush())
            .and_then(|()| {
                if self.fsync {
                    self.file.sync_all()
                } else {
                    Ok(())
                }
            });
        if let Err(e) = written {
            self.failed = true;
            return Err(e);
        }
        let assigned = self.next_seq;
        self.next_seq += 1;
        Ok(assigned)
    }

    /// Flush any buffered bytes. (Append already flushes; this is for
    /// explicit checkpoints when toggling `fsync`.)
    pub fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }

    /// Force the file to stable storage now.
    pub fn sync_all(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_append_after_a_failed_write() {
        let path = std::env::temp_dir().join(format!("nmea-journal-failed-{}", std::process::id()));
        std::fs::remove_file(&path).ok();
        let mut w = Writer::open(&path).unwrap();
        // A read-only handle makes the write fail.
        let good = std::mem::replace(&mut w.file, File::open(&path).unwrap());
        assert!(w.append(&Map::new()).is_err());
        w.file = good;
        assert!(w.append(&Map::new()).is_err());
        std::fs::remove_file(&path).ok();
    }
}
