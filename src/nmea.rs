//! Hand-rolled NMEA 0183 sentence parser with checksum verification.
//!
//! Zero external dependencies. Supports the six sentence types a typical
//! boat instrument loop emits at 10 Hz:
//!
//! | Type | Meaning |
//! |------|---------|
//! | GGA  | Global Positioning System Fix Data (time, lat, lon, quality, sats, HDOP, altitude) |
//! | GSA  | GNSS DOP and Active Satellites (fix type, PRNs, PDOP, HDOP, VDOP) |
//! | DBT  | Depth Below Transducer (feet, meters, fathoms) |
//! | DPT  | Depth (meters, offset) |
//! | MWV  | Wind Speed and Angle (relative or true) |
//! | XDR  | Transducer Measurements (typed key-value pairs) |
//!
//! Every sentence carries an XOR checksum between `$` and `*`. The parser
//! verifies it before parsing fields and rejects sentences with a bad
//! checksum — corrupted serial data is common on a boat and silently
//! accepting a garbled position is worse than dropping the sentence.
//!
//! # Sentence format
//!
//! ```text
//! $TTHHH,field1,field2,...*CS\r\n
//! ```
//!
//! - `TT` = talker ID (GP=GPS, SD=depth sounder, WI=wind, II=integrated)
//! - `HHH` = sentence type
//! - `CS` = two-hex-digit XOR checksum of everything between `$` and `*`

use std::error::Error;
use std::fmt;

/// Result alias for NMEA parse operations.
pub type Result<T> = std::result::Result<T, NmeaError>;

/// Every way NMEA parsing can fail.
#[derive(Debug, PartialEq, Eq)]
pub enum NmeaError {
    /// The sentence does not start with `$`.
    NoDollarSign,
    /// No `*` checksum separator found.
    NoChecksum,
    /// Checksum is not two hex digits.
    BadChecksumFormat,
    /// The computed XOR checksum does not match the stated one.
    ChecksumMismatch {
        /// What the checksum should be.
        expected: u8,
        /// What the sentence claims.
        found: u8,
    },
    /// The sentence type is not one of the six supported types.
    UnsupportedSentenceType(String),
    /// A required numeric field is present but not parseable as a number.
    BadNumber {
        /// The field index (0 = first field after sentence type).
        field: usize,
        /// The offending text.
        text: String,
    },
    /// A required field is empty or missing.
    MissingField(usize),
    /// A field holds something that is not allowed there.
    BadField {
        /// The field index (0 = first field after sentence type).
        field: usize,
        /// The offending text.
        text: String,
    },
}

impl fmt::Display for NmeaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NmeaError::NoDollarSign => write!(f, "sentence does not start with '$'"),
            NmeaError::NoChecksum => write!(f, "no '*' checksum separator"),
            NmeaError::BadChecksumFormat => write!(f, "checksum is not two hex digits"),
            NmeaError::ChecksumMismatch { expected, found } => {
                write!(
                    f,
                    "checksum mismatch: expected {expected:02X}, found {found:02X}"
                )
            }
            NmeaError::UnsupportedSentenceType(t) => write!(f, "unsupported sentence type: {t}"),
            NmeaError::BadNumber { field, text } => {
                write!(f, "field {field}: not a number: {text:?}")
            }
            NmeaError::MissingField(i) => write!(f, "missing required field {i}"),
            NmeaError::BadField { field, text } => {
                write!(f, "field {field}: not allowed: {text:?}")
            }
        }
    }
}

impl Error for NmeaError {}

// ---------------------------------------------------------------------------
// Checksum
// ---------------------------------------------------------------------------

/// XOR of every byte between `$` and `*`.
pub fn checksum(body: &str) -> u8 {
    body.bytes().fold(0u8, |acc, b| acc ^ b)
}

/// Format the checksum as two uppercase hex digits (the NMEA convention).
pub fn checksum_hex(body: &str) -> String {
    format!("{:02X}", checksum(body))
}

/// Build a complete NMEA sentence: `$body*CS`.
pub fn build_sentence(body: &str) -> String {
    format!("${}*{}", body, checksum_hex(body))
}

// ---------------------------------------------------------------------------
// Parsed sentences
// ---------------------------------------------------------------------------

/// A parsed NMEA sentence, typed by content.
#[derive(Debug, Clone, PartialEq)]
pub enum Sentence {
    /// GGA — position fix.
    Gga(Gga),
    /// GSA — satellite status / DOP.
    Gsa(Gsa),
    /// DBT — depth below transducer.
    Dbt(Dbt),
    /// DPT — depth with offset.
    Dpt(Dpt),
    /// MWV — wind speed and angle.
    Mwv(Mwv),
    /// XDR — typed transducer measurements.
    Xdr(Xdr),
}

/// GGA — Global Positioning System Fix Data.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Gga {
    /// UTC time as `hhmmss.ss` string (NMEA native format; parsing to
    /// seconds is application policy).
    pub utc_time: Option<String>,
    /// Latitude in decimal degrees (negative = South).
    pub latitude: Option<f64>,
    /// Longitude in decimal degrees (negative = West).
    pub longitude: Option<f64>,
    /// GPS fix quality: 0 = invalid, 1 = GPS fix, 2 = DGPS fix.
    pub quality: Option<u8>,
    /// Number of satellites in use.
    pub num_satellites: Option<u32>,
    /// Horizontal dilution of precision.
    pub hdop: Option<f64>,
    /// Altitude above mean sea level, meters.
    pub altitude_m: Option<f64>,
    /// Geoid separation, meters.
    pub geoid_sep_m: Option<f64>,
}

/// GSA — GNSS DOP and Active Satellites.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Gsa {
    /// Mode 2: 'M' = manual, 'A' = automatic.
    pub mode_2: Option<char>,
    /// Fix type: 1 = none, 2 = 2D, 3 = 3D.
    pub fix_type: Option<u8>,
    /// PRN numbers of satellites used in the fix.
    pub satellite_prns: Vec<u8>,
    /// Position dilution of precision.
    pub pdop: Option<f64>,
    /// Horizontal dilution of precision.
    pub hdop: Option<f64>,
    /// Vertical dilution of precision.
    pub vdop: Option<f64>,
}

/// DBT — Depth Below Transducer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dbt {
    /// Depth in feet.
    pub depth_feet: Option<f64>,
    /// Depth in meters.
    pub depth_meters: Option<f64>,
    /// Depth in fathoms.
    pub depth_fathoms: Option<f64>,
}

/// DPT — Depth.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dpt {
    /// Depth in meters.
    pub depth_meters: Option<f64>,
    /// Transducer offset from surface (positive = below surface).
    pub offset_m: Option<f64>,
}

/// MWV — Wind Speed and Angle.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mwv {
    /// Wind angle in degrees.
    pub angle_deg: Option<f64>,
    /// Reference: 'R' = relative (apparent), 'T' = true.
    pub reference: Option<char>,
    /// Wind speed.
    pub speed: Option<f64>,
    /// Speed units: 'K' = km/h, 'M' = m/s, 'N' = knots, 'S' = mph.
    pub speed_units: Option<char>,
    /// Data status: 'A' = valid, 'V' = invalid.
    pub status: Option<char>,
}

/// XDR — Transducer Measurements (typed key-value pairs).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Xdr {
    /// Individual transducer readings. Each group of four fields is one
    /// reading: type, value, unit, name.
    pub readings: Vec<XdrReading>,
}

/// One transducer reading within an XDR sentence.
#[derive(Debug, Clone, PartialEq)]
pub struct XdrReading {
    /// The measured value, `None` if the transducer sent none.
    pub value: Option<f64>,
    /// Unit of measure (e.g. "C" = Celsius, "R" = RPM, "P" = percent).
    pub unit: String,
    /// Transducer name (e.g. "ENGINE_RPM", "COOLANT_TEMP").
    pub name: String,
    /// Transducer type code (e.g. "C" = temperature, "T" = tachometer).
    pub transducer_type: String,
}

// ---------------------------------------------------------------------------
// Top-level parse
// ---------------------------------------------------------------------------

/// Parse a complete NMEA sentence (with `$` prefix and `*CS` checksum).
///
/// The checksum is verified first; a mismatch means the serial line was
/// corrupted and the sentence is rejected before any field parsing.
///
/// # Errors
///
/// Any [`NmeaError`] variant, depending on what is wrong.
///
/// # Example
///
/// ```
/// use nmea_journal::nmea::{self, Sentence};
///
/// let s = nmea::parse("$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47").unwrap();
/// if let Sentence::Gga(gga) = s {
///     assert!((gga.latitude.unwrap() - 48.1173).abs() < 1e-4);
///     assert!((gga.longitude.unwrap() - 11.516666).abs() < 1e-4);
/// }
/// ```
pub fn parse(line: &str) -> Result<Sentence> {
    let line = line.trim_end_matches(['\r', '\n']);
    let body_and_check = line.strip_prefix('$').ok_or(NmeaError::NoDollarSign)?;
    let star_pos = body_and_check.find('*').ok_or(NmeaError::NoChecksum)?;
    let body = &body_and_check[..star_pos];
    let check_str = &body_and_check[star_pos + 1..];

    if check_str.len() != 2 || !check_str.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(NmeaError::BadChecksumFormat);
    }
    let found = u8::from_str_radix(check_str, 16).map_err(|_| NmeaError::BadChecksumFormat)?;
    let expected = checksum(body);
    if found != expected {
        return Err(NmeaError::ChecksumMismatch { expected, found });
    }

    parse_body(body)
}

/// Parse the body (between `$` and `*`) after checksum verification.
/// Also useful for testing with known-good bodies.
pub fn parse_body(body: &str) -> Result<Sentence> {
    let fields: Vec<&str> = body.split(',').collect();
    let sentence_id = fields.first().copied().unwrap_or_default();
    // Two characters of talker, three of type. `P...` is proprietary.
    let standard = sentence_id.len() == 5
        && sentence_id.bytes().all(|b| b.is_ascii_alphanumeric())
        && !sentence_id.starts_with('P');
    if !standard {
        return Err(NmeaError::UnsupportedSentenceType(sentence_id.to_string()));
    }
    let stype = &sentence_id[2..];

    match stype {
        "GGA" => Ok(Sentence::Gga(parse_gga(&fields)?)),
        "GSA" => Ok(Sentence::Gsa(parse_gsa(&fields)?)),
        "DBT" => Ok(Sentence::Dbt(parse_dbt(&fields)?)),
        "DPT" => Ok(Sentence::Dpt(parse_dpt(&fields)?)),
        "MWV" => Ok(Sentence::Mwv(parse_mwv(&fields)?)),
        "XDR" => Ok(Sentence::Xdr(parse_xdr(&fields)?)),
        other => Err(NmeaError::UnsupportedSentenceType(other.to_string())),
    }
}

// ---------------------------------------------------------------------------
// Per-type parsers
// ---------------------------------------------------------------------------

fn bad_number(i: usize, s: &str) -> NmeaError {
    NmeaError::BadNumber {
        field: i - 1,
        text: s.to_string(),
    }
}

fn bad_field(i: usize, s: &str) -> NmeaError {
    NmeaError::BadField {
        field: i - 1,
        text: s.to_string(),
    }
}

/// A finite number, or `None` if the field is empty or absent.
fn num(fields: &[&str], i: usize) -> Result<Option<f64>> {
    match fields.get(i) {
        None | Some(&"") => Ok(None),
        Some(&s) => match s.parse::<f64>() {
            Ok(v) if v.is_finite() => Ok(Some(v)),
            _ => Err(bad_number(i, s)),
        },
    }
}

fn uint<T: std::str::FromStr>(fields: &[&str], i: usize) -> Result<Option<T>> {
    match fields.get(i) {
        None | Some(&"") => Ok(None),
        Some(&s) => s.parse::<T>().map(Some).map_err(|_| bad_number(i, s)),
    }
}

/// A one-character flag.
fn flag(fields: &[&str], i: usize) -> Result<Option<char>> {
    match fields.get(i) {
        None | Some(&"") => Ok(None),
        Some(&s) => {
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Ok(Some(c)),
                _ => Err(bad_field(i, s)),
            }
        }
    }
}

/// NMEA (d)ddmm.mmmm in field `i`, hemisphere in field `i + 1`, to decimal
/// degrees.
fn coordinate(
    fields: &[&str],
    i: usize,
    positive: &str,
    negative: &str,
    limit: f64,
) -> Result<Option<f64>> {
    let Some(dm) = num(fields, i)? else {
        return Ok(None);
    };
    let deg = (dm / 100.0).trunc();
    let minutes = dm - deg * 100.0;
    let dec = deg + minutes / 60.0;
    if !(dm >= 0.0 && minutes < 60.0 && dec <= limit) {
        return Err(bad_field(i, fields[i]));
    }
    match fields.get(i + 1) {
        Some(&h) if h == positive => Ok(Some(dec)),
        Some(&h) if h == negative => Ok(Some(-dec)),
        Some(&h) if !h.is_empty() => Err(bad_field(i + 1, h)),
        _ => Err(NmeaError::MissingField(i)),
    }
}

fn parse_gga(fields: &[&str]) -> Result<Gga> {
    // fields[0] = "GPGGA" (talker + type)
    // fields[1] = UTC time, fields[2] = lat, fields[3] = N/S,
    // fields[4] = lon, fields[5] = E/W, fields[6] = quality,
    // fields[7] = num sats, fields[8] = HDOP, fields[9] = altitude,
    // fields[10] = M (altitude units), fields[11] = geoid sep,
    // fields[12] = M (geoid units)
    let utc_time = fields
        .get(1)
        .filter(|s| !s.is_empty())
        .map(|s| (*s).to_string());
    let latitude = coordinate(fields, 2, "N", "S", 90.0)?;
    let longitude = coordinate(fields, 4, "E", "W", 180.0)?;
    let quality = uint(fields, 6)?;
    let num_satellites = uint(fields, 7)?;
    let hdop = num(fields, 8)?;
    let altitude_m = num(fields, 9)?;
    let geoid_sep_m = num(fields, 11)?;

    Ok(Gga {
        utc_time,
        latitude,
        longitude,
        quality,
        num_satellites,
        hdop,
        altitude_m,
        geoid_sep_m,
    })
}

fn parse_gsa(fields: &[&str]) -> Result<Gsa> {
    let mode_2 = flag(fields, 1)?;
    let fix_type = uint(fields, 2)?;
    // fields[3..=14] = up to 12 satellite PRNs
    let mut satellite_prns = Vec::new();
    for i in 3..=14 {
        satellite_prns.extend(uint::<u8>(fields, i)?);
    }
    let pdop = num(fields, 15)?;
    let hdop = num(fields, 16)?;
    let vdop = num(fields, 17)?;

    Ok(Gsa {
        mode_2,
        fix_type,
        satellite_prns,
        pdop,
        hdop,
        vdop,
    })
}

fn parse_dbt(fields: &[&str]) -> Result<Dbt> {
    // $SDDBT,feet,f,meters,M,fathoms,F
    Ok(Dbt {
        depth_feet: num(fields, 1)?,
        depth_meters: num(fields, 3)?,
        depth_fathoms: num(fields, 5)?,
    })
}

fn parse_dpt(fields: &[&str]) -> Result<Dpt> {
    // $SDDPT,meters,offset
    Ok(Dpt {
        depth_meters: num(fields, 1)?,
        offset_m: num(fields, 2)?,
    })
}

fn parse_mwv(fields: &[&str]) -> Result<Mwv> {
    // $WIMWV,angle,R,speed,N,A
    let angle_deg = num(fields, 1)?;
    let reference = flag(fields, 2)?;
    let speed = num(fields, 3)?;
    let speed_units = flag(fields, 4)?;
    let status = flag(fields, 5)?;

    Ok(Mwv {
        angle_deg,
        reference,
        speed,
        speed_units,
        status,
    })
}

fn parse_xdr(fields: &[&str]) -> Result<Xdr> {
    // $IIXDR,type,value,unit,name[, type,value,unit,name ...]
    let groups = fields[1..].chunks(4);
    let mut readings = Vec::new();
    for (g, group) in groups.enumerate() {
        let [kind, _, unit, name] = group else {
            // A reading cut short is an error, not something to drop.
            return Err(NmeaError::MissingField(fields.len() - 1));
        };
        readings.push(XdrReading {
            transducer_type: kind.to_string(),
            value: num(fields, 4 * g + 2)?,
            unit: unit.to_string(),
            name: name.to_string(),
        });
    }
    Ok(Xdr { readings })
}

// --------------------------------------------------------------------------
// Tests
// --------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_canary() {
        // The classic NMEA example: "GPGGA,...*47" checksum.
        assert_eq!(
            checksum("GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,"),
            0x47
        );
    }

    #[test]
    fn build_sentence_round_trip() {
        let body = "GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,";
        let s = build_sentence(body);
        assert!(parse(&s).is_ok());
    }

    #[test]
    fn bad_checksum_rejected() {
        let s = parse("$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*99");
        assert!(matches!(s, Err(NmeaError::ChecksumMismatch { .. })));
    }

    #[test]
    fn no_dollar_sign() {
        assert_eq!(parse("GPGGA,123519*47"), Err(NmeaError::NoDollarSign));
    }

    #[test]
    fn no_checksum() {
        assert_eq!(parse("$GPGGA,123519"), Err(NmeaError::NoChecksum));
    }

    #[test]
    fn gga_position_fix() {
        let s = parse("$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47").unwrap();
        match s {
            Sentence::Gga(g) => {
                assert_eq!(g.utc_time, Some("123519".into()));
                assert!((g.latitude.unwrap() - 48.1173).abs() < 1e-4);
                assert!((g.longitude.unwrap() - 11.516666).abs() < 1e-4);
                assert_eq!(g.quality, Some(1));
                assert_eq!(g.num_satellites, Some(8));
                assert!((g.hdop.unwrap() - 0.9).abs() < 1e-9);
                assert!((g.altitude_m.unwrap() - 545.4).abs() < 1e-9);
                assert!((g.geoid_sep_m.unwrap() - 46.9).abs() < 1e-9);
            }
            other => panic!("expected GGA, got {other:?}"),
        }
    }

    #[test]
    fn gga_south_west_hemisphere() {
        let body = "GPGGA,235959,3354.000,S,15112.000,W,1,05,1.2,50.0,M,20.0,M,,";
        let s = parse(&build_sentence(body)).unwrap();
        match s {
            Sentence::Gga(g) => {
                assert!(g.latitude.unwrap() < 0.0); // South
                assert!(g.longitude.unwrap() < 0.0); // West
            }
            _ => panic!("expected GGA"),
        }
    }

    #[test]
    fn gsa_satellite_status() {
        let body = "GPGSA,A,3,04,05,09,12,17,19,23,24,26,31,,,1.8,1.0,1.5";
        let s = parse(&build_sentence(body)).unwrap();
        match s {
            Sentence::Gsa(g) => {
                assert_eq!(g.mode_2, Some('A'));
                assert_eq!(g.fix_type, Some(3));
                assert_eq!(g.satellite_prns.len(), 10);
                assert!((g.pdop.unwrap() - 1.8).abs() < 1e-9);
                assert!((g.hdop.unwrap() - 1.0).abs() < 1e-9);
                assert!((g.vdop.unwrap() - 1.5).abs() < 1e-9);
            }
            _ => panic!("expected GSA"),
        }
    }

    #[test]
    fn dbt_depth() {
        let body = "SDDBT,30.2,f,9.2,M,5.0,F";
        let s = parse(&build_sentence(body)).unwrap();
        match s {
            Sentence::Dbt(d) => {
                assert!((d.depth_feet.unwrap() - 30.2).abs() < 1e-9);
                assert!((d.depth_meters.unwrap() - 9.2).abs() < 1e-9);
                assert!((d.depth_fathoms.unwrap() - 5.0).abs() < 1e-9);
            }
            _ => panic!("expected DBT"),
        }
    }

    #[test]
    fn dpt_depth() {
        let body = "SDDPT,9.2,0.5";
        let s = parse(&build_sentence(body)).unwrap();
        match s {
            Sentence::Dpt(d) => {
                assert!((d.depth_meters.unwrap() - 9.2).abs() < 1e-9);
                assert!((d.offset_m.unwrap() - 0.5).abs() < 1e-9);
            }
            _ => panic!("expected DPT"),
        }
    }

    #[test]
    fn mwv_relative_wind() {
        let body = "WIMWV,214.0,R,12.0,N,A";
        let s = parse(&build_sentence(body)).unwrap();
        match s {
            Sentence::Mwv(m) => {
                assert!((m.angle_deg.unwrap() - 214.0).abs() < 1e-9);
                assert_eq!(m.reference, Some('R'));
                assert!((m.speed.unwrap() - 12.0).abs() < 1e-9);
                assert_eq!(m.speed_units, Some('N'));
                assert_eq!(m.status, Some('A'));
            }
            _ => panic!("expected MWV"),
        }
    }

    #[test]
    fn xdr_engine_readings() {
        let body = "IIXDR,T,1500.0,R,ENGINE_RPM,C,80.0,C,COOLANT_TEMP";
        let s = parse(&build_sentence(body)).unwrap();
        match s {
            Sentence::Xdr(x) => {
                assert_eq!(x.readings.len(), 2);
                assert!((x.readings[0].value.unwrap() - 1500.0).abs() < 1e-9);
                assert_eq!(x.readings[0].unit, "R");
                assert_eq!(x.readings[0].name, "ENGINE_RPM");
                assert!((x.readings[1].value.unwrap() - 80.0).abs() < 1e-9);
                assert_eq!(x.readings[1].unit, "C");
                assert_eq!(x.readings[1].name, "COOLANT_TEMP");
            }
            _ => panic!("expected XDR"),
        }
    }

    #[test]
    fn unsupported_sentence_type() {
        let body = "GPTXT,01,01,02,hello";
        let s = parse(&build_sentence(body));
        assert!(matches!(s, Err(NmeaError::UnsupportedSentenceType(_))));
    }

    #[test]
    fn crlf_tolerated() {
        let body = "SDDPT,5.0,0.0";
        let s = build_sentence(body);
        let with_crlf = format!("{s}\r\n");
        assert!(parse(&with_crlf).is_ok());
    }
}
