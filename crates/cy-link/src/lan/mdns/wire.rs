//! The few DNS messages mDNS needs: a strict, bounded parser and an encoder without name compression.
//!
//! Only PTR, SRV, TXT, A and AAAA records are kept; others are skipped after their lengths are checked. Every
//! count, length and name is bounded, and a compression pointer must point strictly before the label that
//! holds it, so a pointer can never loop. The parser is pure: it only reads the bytes it is given.

use std::net::{Ipv4Addr, Ipv6Addr};

/// The largest packet read or sent (RFC 6762 section 17).
pub const MAX_PACKET: usize = 9000;
/// The most questions read from one packet.
pub const MAX_QUESTIONS: usize = 32;
/// The most records read from one packet, over all sections.
pub const MAX_RECORDS: usize = 64;
/// The most strings read from one TXT record.
pub const MAX_TXT_STRINGS: usize = 16;
/// The longest name on the wire (RFC 1035 section 2.3.4).
const MAX_NAME: usize = 255;
const MAX_LABEL: usize = 63;
/// The most compression pointers followed while reading one name.
const MAX_JUMPS: usize = 16;
const HEADER: usize = 12;
const POINTER: u8 = 0xc0;
const FLAG_RESPONSE: u16 = 0x8000;
const FLAG_AUTHORITATIVE: u16 = 0x0400;
const OPCODE_MASK: u16 = 0x7800;
const RCODE_MASK: u16 = 0x000f;
/// The class bits without the cache-flush (records) or unicast-response (questions) bit.
const CLASS_MASK: u16 = 0x7fff;
const CACHE_FLUSH: u16 = 0x8000;
const CLASS_IN: u16 = 1;

/// Record and question types.
pub mod rtype {
    /// An IPv4 address.
    pub const A: u16 = 1;
    /// A pointer to an instance.
    pub const PTR: u16 = 12;
    /// Text strings.
    pub const TXT: u16 = 16;
    /// An IPv6 address.
    pub const AAAA: u16 = 28;
    /// The host and port of an instance.
    pub const SRV: u16 = 33;
    /// Any type.
    pub const ANY: u16 = 255;
}

/// Why a packet was not read or not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WireError {
    /// It ends before a value it announces.
    #[error("truncated packet")]
    Truncated,
    /// A name is too long, has an empty or long label, or a pointer that does not point back.
    #[error("bad name")]
    BadName,
    /// More questions or records than allowed.
    #[error("too many entries")]
    TooMany,
    /// A record's data does not match its type, or bytes are left over.
    #[error("bad record")]
    BadRecord,
    /// Not a standard query or response, or larger than [`MAX_PACKET`].
    #[error("unsupported packet")]
    Unsupported,
}

/// A domain name as labels, compared without regard to ASCII case.
#[derive(Debug, Clone, Eq)]
pub struct Name(Vec<Vec<u8>>);

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .zip(&other.0)
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    }
}

impl Name {
    /// A name from dotted text such as `_supercy._tcp.local.`.
    ///
    /// # Errors
    ///
    /// Returns [`WireError::BadName`] for an empty or long label or a long name.
    pub fn parse(text: &str) -> Result<Self, WireError> {
        let labels: Vec<Vec<u8>> = text
            .trim_end_matches('.')
            .split('.')
            .map(|label| label.as_bytes().to_vec())
            .collect();
        let name = Self(labels);
        name.check()?;
        Ok(name)
    }

    /// This name with `label` in front.
    ///
    /// # Errors
    ///
    /// Returns [`WireError::BadName`] when the result is not a valid name.
    pub fn child(&self, label: &str) -> Result<Self, WireError> {
        let mut labels = vec![label.as_bytes().to_vec()];
        labels.extend(self.0.iter().cloned());
        let name = Self(labels);
        name.check()?;
        Ok(name)
    }

    /// The first label and the rest of the name.
    #[must_use]
    pub fn split_first(&self) -> Option<(&[u8], Self)> {
        let (first, rest) = self.0.split_first()?;
        Some((first.as_slice(), Self(rest.to_vec())))
    }

    /// Dotted text with a final dot; labels that are not printable ASCII come out lossily.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for label in &self.0 {
            text.push_str(&String::from_utf8_lossy(label));
            text.push('.');
        }
        text
    }

    fn wire_len(&self) -> usize {
        self.0.iter().map(|label| label.len() + 1).sum::<usize>() + 1
    }

    fn check(&self) -> Result<(), WireError> {
        let labels_ok = self
            .0
            .iter()
            .all(|label| !label.is_empty() && label.len() <= MAX_LABEL);
        if labels_ok && !self.0.is_empty() && self.wire_len() <= MAX_NAME {
            Ok(())
        } else {
            Err(WireError::BadName)
        }
    }

    fn encode(&self, out: &mut Vec<u8>) {
        for label in &self.0 {
            // Labels are checked to be at most 63 bytes.
            out.push(u8::try_from(label.len()).unwrap_or(0));
            out.extend_from_slice(label);
        }
        out.push(0);
    }
}

/// One question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The name asked about.
    pub name: Name,
    /// The type asked for, see [`rtype`].
    pub qtype: u16,
}

/// What a record says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RData {
    /// A pointer to an instance.
    Ptr(Name),
    /// The host and port of an instance.
    Srv {
        /// The port.
        port: u16,
        /// The host name.
        target: Name,
    },
    /// Text strings.
    Txt(Vec<Vec<u8>>),
    /// An IPv4 address.
    A(Ipv4Addr),
    /// An IPv6 address.
    Aaaa(Ipv6Addr),
}

impl RData {
    fn rtype(&self) -> u16 {
        match self {
            Self::Ptr(_) => rtype::PTR,
            Self::Srv { .. } => rtype::SRV,
            Self::Txt(_) => rtype::TXT,
            Self::A(_) => rtype::A,
            Self::Aaaa(_) => rtype::AAAA,
        }
    }
}

/// One record of a known type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Its owner name.
    pub name: Name,
    /// Seconds it stays valid; 0 says goodbye.
    pub ttl: u32,
    /// What it says.
    pub data: RData,
}

/// A query or a response.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Message {
    /// A response (else a query).
    pub is_response: bool,
    /// The questions.
    pub questions: Vec<Question>,
    /// The records of known types, from every section in order.
    pub records: Vec<Record>,
}

/// Reads a packet.
///
/// # Errors
///
/// Returns [`WireError`] for anything malformed, too large or not a standard query or response.
pub fn parse(packet: &[u8]) -> Result<Message, WireError> {
    if packet.len() > MAX_PACKET {
        return Err(WireError::Unsupported);
    }
    let mut reader = Reader { packet, at: 0 };
    let _id = reader.u16()?;
    let flags = reader.u16()?;
    if flags & (OPCODE_MASK | RCODE_MASK) != 0 {
        return Err(WireError::Unsupported);
    }
    let questions = usize::from(reader.u16()?);
    let records = [reader.u16()?, reader.u16()?, reader.u16()?]
        .iter()
        .map(|n| usize::from(*n))
        .sum::<usize>();
    if questions > MAX_QUESTIONS || records > MAX_RECORDS {
        return Err(WireError::TooMany);
    }
    let mut message = Message {
        is_response: flags & FLAG_RESPONSE != 0,
        questions: Vec::with_capacity(questions),
        records: Vec::new(),
    };
    for _ in 0..questions {
        let name = reader.name()?;
        let qtype = reader.u16()?;
        let _class = reader.u16()?;
        message.questions.push(Question { name, qtype });
    }
    for _ in 0..records {
        if let Some(record) = reader.record()? {
            message.records.push(record);
        }
    }
    if reader.at != packet.len() {
        return Err(WireError::BadRecord);
    }
    Ok(message)
}

struct Reader<'a> {
    packet: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], WireError> {
        let end = self.at.checked_add(len).ok_or(WireError::Truncated)?;
        let bytes = self.packet.get(self.at..end).ok_or(WireError::Truncated)?;
        self.at = end;
        Ok(bytes)
    }

    fn u16(&mut self) -> Result<u16, WireError> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, WireError> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// A name at the current position; pointers are followed only backwards.
    fn name(&mut self) -> Result<Name, WireError> {
        let (name, end) = read_name(self.packet, self.at)?;
        self.at = end;
        Ok(name)
    }

    /// One record; `None` for a type this parser does not keep.
    fn record(&mut self) -> Result<Option<Record>, WireError> {
        let name = self.name()?;
        let rtype = self.u16()?;
        let class = self.u16()?;
        let ttl = self.u32()?;
        let len = usize::from(self.u16()?);
        let start = self.at;
        let data = self.take(len)?;
        if class & CLASS_MASK != CLASS_IN {
            return Ok(None);
        }
        let data = match rtype {
            rtype::A => RData::A(Ipv4Addr::from(
                <[u8; 4]>::try_from(data).map_err(|_| WireError::BadRecord)?,
            )),
            rtype::AAAA => RData::Aaaa(Ipv6Addr::from(
                <[u8; 16]>::try_from(data).map_err(|_| WireError::BadRecord)?,
            )),
            rtype::TXT => RData::Txt(txt_strings(data)?),
            rtype::PTR => RData::Ptr(self.name_within(start, len)?),
            rtype::SRV => {
                let mut fields = Reader {
                    packet: self.packet,
                    at: start,
                };
                let _priority = fields.u16()?;
                let _weight = fields.u16()?;
                let port = fields.u16()?;
                let (target, end) = read_name(self.packet, fields.at)?;
                if end != start + len {
                    return Err(WireError::BadRecord);
                }
                RData::Srv { port, target }
            }
            _ => return Ok(None),
        };
        Ok(Some(Record { name, ttl, data }))
    }

    /// A name that must fill the record data at `start..start + len` exactly.
    fn name_within(&self, start: usize, len: usize) -> Result<Name, WireError> {
        let (name, end) = read_name(self.packet, start)?;
        if end == start + len {
            Ok(name)
        } else {
            Err(WireError::BadRecord)
        }
    }
}

/// Reads the name at `at`, returning it and the position after it (after the first pointer, if any).
fn read_name(packet: &[u8], at: usize) -> Result<(Name, usize), WireError> {
    let mut labels: Vec<Vec<u8>> = Vec::new();
    let mut wire_len = 1;
    let mut pos = at;
    let mut end = None;
    let mut jumps = 0;
    loop {
        let len = *packet.get(pos).ok_or(WireError::Truncated)?;
        if len & POINTER == POINTER {
            let low = *packet.get(pos + 1).ok_or(WireError::Truncated)?;
            let target = usize::from(u16::from_be_bytes([len & !POINTER, low]));
            // Strictly backwards, and never into the header: no pointer can loop.
            if target >= pos || target < HEADER || jumps >= MAX_JUMPS {
                return Err(WireError::BadName);
            }
            jumps += 1;
            end.get_or_insert(pos + 2);
            pos = target;
            continue;
        }
        if len & POINTER != 0 {
            return Err(WireError::BadName);
        }
        if len == 0 {
            break;
        }
        let len = usize::from(len);
        let label = packet
            .get(pos + 1..pos + 1 + len)
            .ok_or(WireError::Truncated)?;
        wire_len += len + 1;
        if wire_len > MAX_NAME {
            return Err(WireError::BadName);
        }
        labels.push(label.to_vec());
        pos += 1 + len;
    }
    if labels.is_empty() {
        return Err(WireError::BadName);
    }
    Ok((Name(labels), end.unwrap_or(pos + 1)))
}

fn txt_strings(mut data: &[u8]) -> Result<Vec<Vec<u8>>, WireError> {
    let mut strings = Vec::new();
    while let Some((&len, rest)) = data.split_first() {
        let len = usize::from(len);
        let string = rest.get(..len).ok_or(WireError::BadRecord)?;
        if strings.len() >= MAX_TXT_STRINGS {
            return Err(WireError::TooMany);
        }
        if !string.is_empty() {
            strings.push(string.to_vec());
        }
        data = &rest[len..];
    }
    Ok(strings)
}

/// Writes a message: a query asks for multicast answers; a response is authoritative and its records other
/// than PTR flush caches.
///
/// # Errors
///
/// Returns [`WireError::TooMany`] for more entries than one packet may hold, [`WireError::BadRecord`] for a
/// TXT string over 255 bytes, and [`WireError::Unsupported`] when the packet would exceed [`MAX_PACKET`].
pub fn encode(message: &Message) -> Result<Vec<u8>, WireError> {
    if message.questions.len() > MAX_QUESTIONS || message.records.len() > MAX_RECORDS {
        return Err(WireError::TooMany);
    }
    let mut out = Vec::with_capacity(512);
    let flags = if message.is_response {
        FLAG_RESPONSE | FLAG_AUTHORITATIVE
    } else {
        0
    };
    let count = |n: usize| u16::try_from(n).map_err(|_| WireError::TooMany);
    for value in [
        0,
        flags,
        count(message.questions.len())?,
        count(message.records.len())?,
        0,
        0,
    ] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    for question in &message.questions {
        question.name.encode(&mut out);
        out.extend_from_slice(&question.qtype.to_be_bytes());
        out.extend_from_slice(&CLASS_IN.to_be_bytes());
    }
    for record in &message.records {
        encode_record(record, &mut out)?;
    }
    if out.len() > MAX_PACKET {
        return Err(WireError::Unsupported);
    }
    Ok(out)
}

fn encode_record(record: &Record, out: &mut Vec<u8>) -> Result<(), WireError> {
    record.name.encode(out);
    out.extend_from_slice(&record.data.rtype().to_be_bytes());
    let class = if matches!(record.data, RData::Ptr(_)) {
        CLASS_IN
    } else {
        CLASS_IN | CACHE_FLUSH
    };
    out.extend_from_slice(&class.to_be_bytes());
    out.extend_from_slice(&record.ttl.to_be_bytes());
    let mut data = Vec::new();
    match &record.data {
        RData::Ptr(name) => name.encode(&mut data),
        RData::Srv { port, target } => {
            data.extend_from_slice(&[0, 0, 0, 0]);
            data.extend_from_slice(&port.to_be_bytes());
            target.encode(&mut data);
        }
        RData::Txt(strings) => {
            if strings.len() > MAX_TXT_STRINGS {
                return Err(WireError::TooMany);
            }
            for string in strings {
                data.push(u8::try_from(string.len()).map_err(|_| WireError::BadRecord)?);
                data.extend_from_slice(string);
            }
            if strings.is_empty() {
                data.push(0);
            }
        }
        RData::A(addr) => data.extend_from_slice(&addr.octets()),
        RData::Aaaa(addr) => data.extend_from_slice(&addr.octets()),
    }
    let len = u16::try_from(data.len()).map_err(|_| WireError::Unsupported)?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&data);
    Ok(())
}

#[cfg(test)]
mod tests;
