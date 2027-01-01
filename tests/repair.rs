use nmea_journal::journal::{self, Writer};
use nmea_journal::nmea::{self, build_sentence, Sentence};
use serde_json::{json, Value};
use std::path::PathBuf;

fn temp(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("nmea-journal-{name}-{}", std::process::id()));
    std::fs::remove_file(&p).ok();
    p
}

/// The XDR layout of NMEA 0183: type, value, unit, name.
#[test]
fn standard_xdr_parses() {
    let s = nmea::parse(&build_sentence("IIXDR,C,19.5,C,AirTemp")).unwrap();
    let Sentence::Xdr(x) = s else { panic!() };
    assert_eq!(x.readings[0].name, "AirTemp");
    assert_eq!(x.readings[0].transducer_type, "C");
}

#[test]
fn unusable_sentences_are_errors_not_panics() {
    for body in [
        "Gé€,1",
        "IIXDR,C,19.5,C",
        "SDDPT,nan,0",
        "SDDPT,inf,0",
        "GPGGA,1,4861.000,N,01131.000,E,1",
        "GPGGA,1,4807.000,,01131.000,E,1",
        "GPGSA,A,3,04,zz",
    ] {
        assert!(nmea::parse(&build_sentence(body)).is_err(), "{body}");
    }
}

#[test]
fn floats_come_back_bit_for_bit() {
    let path = temp("floats");
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let values: Vec<f64> = std::iter::from_fn(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        Some(f64::from_bits(state))
    })
    .filter(|v| v.is_finite())
    .take(5000)
    .collect();
    let mut w = Writer::open(&path).unwrap();
    for v in &values {
        w.append(json!({ "v": v }).as_object().unwrap()).unwrap();
    }
    let back: Vec<u64> = journal::iter_events(&path)
        .unwrap()
        .map(|e| e["v"].as_f64().unwrap().to_bits())
        .collect();
    assert!(back.iter().copied().eq(values.iter().map(|v| v.to_bits())));
    std::fs::remove_file(&path).ok();
}

#[test]
fn an_event_that_cannot_be_read_back_is_refused() {
    let path = temp("deep");
    let mut deep = Value::Null;
    for _ in 0..200 {
        deep = json!([deep]);
    }
    let mut w = Writer::open(&path).unwrap();
    assert!(w.append(json!({ "d": deep }).as_object().unwrap()).is_err());
    assert!(journal::scan(&path).unwrap().is_clean());
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_journal_that_lost_its_start_is_refused() {
    let path = temp("head");
    std::fs::write(&path, "{\"seq\":7}\n").unwrap();
    assert!(Writer::open(&path).is_err());
    std::fs::remove_file(&path).ok();
}
