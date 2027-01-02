//! # nmea-journal
//!
//! Single-writer append-only JSONL journal with crash recovery (seq is
//! truth), plus a hand-rolled, checksum-verified NMEA 0183 parser for
//! GGA, GSA, DBT, DPT, MWV, and XDR sentences.
//!
//! ## Journal protocol
//!
//! - Exactly one process ever appends (the gateway). Readers only read,
//!   lock-free: they never take a lock and never block the writer.
//! - One event per line, canonical JSON (sorted keys, compact separators),
//!   flushed on append.
//! - `seq` is contiguous from 0. A torn final line (crash mid-write) is
//!   healed by truncation on the writer's next startup. Readers simply stop
//!   at a torn tail.
//! - Anything other than a torn tail — a seq gap, a bad complete line —
//!   is [`journal::JournalError::Corrupt`]: the writer refuses to continue rather
//!   than silently destroy data.
//!
//! ## NMEA parser
//!
//! Hand-rolled, zero-dependency NMEA 0183 sentence parser with XOR checksum
//! verification. Supports the six sentence types a typical boat instrument
//! loop emits: GGA (position fix), GSA (satellite status / DOP), DBT
//! (depth below transducer), DPT (depth), MWV (wind), XDR (transducer).
//!
//! ## Quick start
//!
//! ```
//! use nmea_journal::journal;
//! use nmea_journal::nmea::{self, Sentence};
//!
//! // Parse a position fix.
//! let s = nmea::parse("$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47").unwrap();
//! match s {
//!     Sentence::Gga(gga) => {
//!         assert!((gga.latitude.unwrap() - 48.1173).abs() < 1e-4);
//!         assert!((gga.longitude.unwrap() - 11.516666).abs() < 1e-4);
//!     }
//!     _ => panic!("expected GGA"),
//! }
//!
//! // Journal an event.
//! let dir = std::env::temp_dir().join(format!(
//!     "nmea-journal-lib-doctest-{}",
//!     std::process::id()
//! ));
//! std::fs::create_dir_all(&dir).unwrap();
//! let path = dir.join("journal.jsonl");
//! let mut w = journal::Writer::open(&path).unwrap();
//! let seq = w.append(&serde_json::json!({"type": "gga", "lat": 48.1173}).as_object().unwrap()).unwrap();
//! assert_eq!(seq, 0);
//! std::fs::remove_dir_all(&dir).ok();
//! ```

pub mod journal;
pub mod nmea;

/// Compiles and runs the README's examples as tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeExamples;
