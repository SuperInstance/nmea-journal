# nmea-journal

Single-writer append-only JSONL journal with crash recovery (seq is truth),
plus a hand-rolled, checksum-verified NMEA 0183 parser for GGA, GSA, DBT,
DPT, MWV, and XDR sentences.

## Journal protocol

- Exactly one process ever appends (the gateway). Readers only read,
  lock-free: they never take a lock and never block the writer.
- One event per line, canonical JSON (sorted keys, compact separators),
  flushed on append.
- `seq` is contiguous from 0. A torn final line (crash mid-write) is healed
  by truncation on the writer's next startup. Readers simply stop at a
  torn tail.
- Anything other than a torn tail — a seq gap, a bad complete line — is
  `JournalError::Corrupt`: the writer refuses to continue rather than
  silently destroying data.

## NMEA parser

Zero-dependency NMEA 0183 sentence parser with XOR checksum verification.
Corrupted serial data is common on a boat; silently accepting a garbled
position is worse than dropping the sentence.

Supports: GGA (position fix), GSA (satellite status/DOP), DBT (depth below
transducer), DPT (depth), MWV (wind), XDR (typed transducer readings).

## Quick start

```rust
use nmea_journal::nmea::{self, Sentence};

fn main() -> Result<(), nmea::NmeaError> {
    let s = nmea::parse("$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47")?;
    if let Sentence::Gga(g) = s {
        println!("lat={:?} lon={:?}", g.latitude, g.longitude);
    }
    Ok(())
}
```

## Install

```toml
[dependencies]
nmea-journal = "0.2"
```

## Version history

See CHANGELOG.md, and see crates.io for releases.

## License

MIT
