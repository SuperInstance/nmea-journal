# Changelog

## 0.1.0 — 2026-12-24

First crates.io release.

- `journal`: single-writer append-only JSONL journal with seq-gap detection,
  torn-tail recovery, and lock-free readers
- `nmea`: hand-rolled NMEA 0183 parser for GGA, GSA, DBT, DPT, MWV, XDR
  with XOR checksum verification
- 14 unit tests + 3 doctests, zero warnings, clippy clean
