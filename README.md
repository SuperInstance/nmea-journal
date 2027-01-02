# nmea-journal

Single-writer append-only JSONL journal with crash recovery (seq is truth),
plus a hand-rolled, checksum-verified NMEA 0183 parser for GGA, GSA, DBT,
DPT, MWV, and XDR sentences.

## Journal protocol

- Exactly one process ever appends: the program that listens to the instruments. Readers only read,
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

## Quick start: the journal

Add `serde_json` beside it, as under [Install](#install). Each event is a JSON object with your own fields. The writer
adds `seq`, counting from 0, beside them.

```rust
use nmea_journal::journal::{iter_events, Writer};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join("trip.jsonl");
    let _ = std::fs::remove_file(&path); // start afresh each time this example runs

    // `path` is a PathBuf or &Path. The file is made if it is missing.
    let mut log = Writer::open(&path)?;
    let seq = log.append(json!({"kind": "wind", "knots": 12.5}).as_object().unwrap())?;
    assert_eq!(seq, 0);
    log.append(json!({"kind": "wind", "knots": 14.0}).as_object().unwrap())?;
    drop(log); // nothing else to close: every append is flushed

    // Reading yields plain `serde_json::Value`s, oldest first.
    let events: Vec<_> = iter_events(&path)?.collect();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1]["knots"], 14.0);
    assert_eq!(events[1]["seq"], 1);
    Ok(())
}
```

| Call, in `nmea_journal::journal` | Result |
|---|---|
| `Writer::open(&Path)` | repairs a torn last line, then appends after it; an error if the file is damaged anywhere else |
| `Writer::open_with(&Path, fsync)` | with `true`, every append also waits for the disk, which is what survives a power cut |
| `writer.append(&Map<String, Value>)` | writes one event; `io::Result<u64>`, its `seq` |
| `iter_events(&Path)` | `io::Result` of an iterator of `Value`; stops at a torn last line |
| `read_last_event(&Path)` | `io::Result<Option<Value>>`, the newest event |
| `scan(&Path)` | checks a file and changes nothing |
| `recover(&Path)` | the repair on its own, with a report |

## Quick start: the parser

```rust
use nmea_journal::nmea::{self, Sentence};

fn main() -> Result<(), nmea::NmeaError> {
    let s = nmea::parse("$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47")?;
    if let Sentence::Gga(g) = s {
        // Every field is an Option: a blank in the sentence is None.
        println!("lat={:?} lon={:?}", g.latitude, g.longitude);
    }
    Ok(())
}
```

`cargo run --example validate` parses sentences, journals them, fakes a crash and recovers.

## Install

```toml
[dependencies]
nmea-journal = "0.2"
serde_json = "1"
```

## Where it fits

- [nmea-route](https://github.com/SuperInstance/nmea-route) reads 19 sentence kinds into exact integers. Use it when you need more than the six here.
- [nmea-lines](https://github.com/SuperInstance/nmea-lines) cuts a serial stream into whole sentences first.
- [newest-only](https://github.com/SuperInstance/newest-only) keeps the latest reading and drops stale ones.

## Version history

See CHANGELOG.md, and see crates.io for releases.

## License

MIT
