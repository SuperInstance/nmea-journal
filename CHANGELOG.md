# Changelog

## 0.2.0

Fixed
- XDR fields were read in the wrong order; standard sentences failed to parse.
- A sentence with a non-ASCII id could panic the parser.
- Infinite or NaN numbers, impossible coordinates and missing hemispheres were accepted.
- Unreadable GSA satellite numbers and cut-off XDR readings were dropped silently.
- Floating-point values could change slightly on reading back.
- An event nested too deeply was written and then corrupted the journal.
- Appending after a failed write could corrupt the journal.

Changed
- A journal whose first `seq` is not 0 is now refused.
- `XdrReading::value` is an `Option`; new error variant `NmeaError::BadField`.
- Sentence ids must be five characters and not proprietary; checksums two hex digits.
- No longer claims byte-for-byte equality with Python's `json.dumps`.

## 0.1.0 — 2026-12-24

First crates.io release.

- `journal`: single-writer append-only JSONL journal with seq-gap detection,
  torn-tail recovery, and lock-free readers
- `nmea`: hand-rolled NMEA 0183 parser for GGA, GSA, DBT, DPT, MWV, XDR
  with XOR checksum verification
- 14 unit tests + 3 doctests, zero warnings, clippy clean
