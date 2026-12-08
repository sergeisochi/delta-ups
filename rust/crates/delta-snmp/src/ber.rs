//! Минимальный BER для SNMPv1 GET: кодирование запроса и разбор ответа.
//!
//! Только то, что нужно: SEQUENCE, INTEGER, OCTET STRING, OID, counters и
//! «нет такого объекта» (noSuchObject/noSuchInstance/endOfMibView).

use std::fmt;

/// Значение varbind-а.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Text(String),
    Counter(u64),
    /// `noSuchObject` / `noSuchInstance` / `endOfMibView`.
    Nothing,
}

impl Value {
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(v) => Some(*v),
            Value::Counter(v) => Some(*v as i64),
            _ => None,
        }
    }

    /// Текст как у Python: пустая октет-строка превращается в `None`.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(s) if !s.is_empty() => Some(s),
            _ => None,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(v) => write!(f, "{v}"),
            Value::Text(s) => write!(f, "{s}"),
            Value::Counter(v) => write!(f, "{v}"),
            Value::Nothing => write!(f, "—"),
        }
    }
}

fn enc_len(out: &mut Vec<u8>, n: usize) {
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let body = n.to_be_bytes();
        let skip = body.iter().take_while(|b| **b == 0).count();
        let body = &body[skip..];
        out.push(0x80 | body.len() as u8);
        out.extend_from_slice(body);
    }
}

fn tlv(out: &mut Vec<u8>, tag: u8, payload: &[u8]) {
    out.push(tag);
    enc_len(out, payload.len());
    out.extend_from_slice(payload);
}

fn enc_int(out: &mut Vec<u8>, v: i64) {
    let body = v.to_be_bytes();
    // Минимальное знаковое представление.
    let mut i = 0;
    while i < 7
        && ((body[i] == 0x00 && body[i + 1] & 0x80 == 0) || (body[i] == 0xFF && body[i + 1] & 0x80 != 0))
    {
        i += 1;
    }
    tlv(out, 0x02, &body[i..]);
}

fn enc_oid(out: &mut Vec<u8>, oid: &str) {
    let parts: Vec<u64> = oid
        .trim_matches('.')
        .split('.')
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().expect("корректный OID"))
        .collect();
    let mut body = Vec::with_capacity(parts.len());
    body.push((parts[0] * 40 + parts[1]) as u8);
    for &p in &parts[2..] {
        if p < 0x80 {
            body.push(p as u8);
        } else {
            let mut chunks = Vec::new();
            let mut v = p;
            while v > 0 {
                chunks.insert(0, (v & 0x7F) as u8);
                v >>= 7;
            }
            let last = chunks.len() - 1;
            for (i, c) in chunks.iter().enumerate() {
                body.push(if i == last { *c } else { c | 0x80 });
            }
        }
    }
    tlv(out, 0x06, &body);
}

/// Собирает SNMPv1 GetRequest на список OID. `req_id` — идентификатор запроса.
pub fn encode_get(community: &str, oids: &[&str], req_id: i64) -> Vec<u8> {
    let mut varbinds = Vec::new();
    for oid in oids {
        let mut vb = Vec::new();
        enc_oid(&mut vb, oid);
        tlv(&mut vb, 0x05, &[]);
        tlv(&mut varbinds, 0x30, &vb);
    }
    let mut pdu = Vec::new();
    enc_int(&mut pdu, req_id);
    enc_int(&mut pdu, 0); // error-status
    enc_int(&mut pdu, 0); // error-index
    tlv(&mut pdu, 0x30, &varbinds);

    let mut msg = Vec::new();
    enc_int(&mut msg, 0); // version: SNMPv1
    tlv(&mut msg, 0x04, community.as_bytes());
    tlv(&mut msg, 0xA0, &pdu);

    let mut out = Vec::new();
    tlv(&mut out, 0x30, &msg);
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tlv<'a> {
    tag: u8,
    body: &'a [u8],
}

fn read_tlv(data: &[u8], mut pos: usize) -> Option<(Tlv<'_>, usize)> {
    let tag = *data.get(pos)?;
    let mut len = *data.get(pos + 1)? as usize;
    pos += 2;
    if len & 0x80 != 0 {
        let n = len & 0x7F;
        if n == 0 || n > 4 {
            return None;
        }
        len = 0;
        for i in 0..n {
            len = (len << 8) | *data.get(pos + i)? as usize;
        }
        pos += n;
    }
    let end = pos.checked_add(len)?;
    let body = data.get(pos..end)?;
    Some((Tlv { tag, body }, end))
}

fn decode_oid(raw: &[u8]) -> Option<String> {
    let first = *raw.first()?;
    let mut parts = vec![(first / 40).to_string(), (first % 40).to_string()];
    let mut val: u64 = 0;
    for &b in &raw[1..] {
        val = (val << 7) | (b & 0x7F) as u64;
        if b & 0x80 == 0 {
            parts.push(val.to_string());
            val = 0;
        }
    }
    Some(parts.join("."))
}

fn decode_value(tlv: Tlv<'_>) -> Value {
    match tlv.tag {
        0x02 => {
            let mut v: i64 = if tlv.body.first().map(|b| b & 0x80 != 0).unwrap_or(false) {
                -1
            } else {
                0
            };
            for &b in tlv.body {
                v = (v << 8) | b as i64;
            }
            Value::Int(v)
        }
        0x04 => Value::Text(String::from_utf8_lossy(tlv.body).trim_end().to_string()),
        0x41 | 0x42 | 0x43 | 0x46 => {
            let mut v: u64 = 0;
            for &b in tlv.body {
                v = (v << 8) | b as u64;
            }
            Value::Counter(v)
        }
        _ => Value::Nothing,
    }
}

/// Разбирает GetResponse в пары `(oid, value)`.
pub fn parse_response(data: &[u8]) -> Option<Vec<(String, Value)>> {
    let (msg, _) = read_tlv(data, 0)?;
    if msg.tag != 0x30 {
        return None;
    }
    let (_, mut pos) = read_tlv(msg.body, 0)?; // version
    let (_, pos2) = read_tlv(msg.body, pos)?; // community
    pos = pos2;
    let (pdu, _) = read_tlv(msg.body, pos)?;
    if pdu.tag != 0xA2 {
        return None;
    }
    let mut p = 0;
    let (_, next) = read_tlv(pdu.body, p)?; // request-id
    p = next;
    let (err_status, next) = read_tlv(pdu.body, p)?;
    p = next;
    let (_, next) = read_tlv(pdu.body, p)?; // error-index
    p = next;
    if let Value::Int(code) = decode_value(err_status) {
        if code != 0 {
            return None;
        }
    }
    let (vbl, _) = read_tlv(pdu.body, p)?;
    let mut out = Vec::new();
    let mut q = 0;
    while q < vbl.body.len() {
        let (vb, next) = read_tlv(vbl.body, q)?;
        q = next;
        let (oid_tlv, r) = read_tlv(vb.body, 0)?;
        let (val_tlv, _) = read_tlv(vb.body, r)?;
        let oid = decode_oid(oid_tlv.body)?;
        out.push((oid, decode_value(val_tlv)));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_int_minimal() {
        let mut out = Vec::new();
        enc_int(&mut out, 0);
        assert_eq!(out, vec![0x02, 0x01, 0x00]);
        let mut out = Vec::new();
        enc_int(&mut out, 128);
        assert_eq!(out, vec![0x02, 0x02, 0x00, 0x80]);
        let mut out = Vec::new();
        enc_int(&mut out, -1);
        assert_eq!(out, vec![0x02, 0x01, 0xFF]);
    }

    #[test]
    fn encode_oid_root() {
        let mut out = Vec::new();
        enc_oid(&mut out, "1.3.6.1.2.1.1.1.0");
        // 06 08 2b 06 01 02 01 01 01 00
        assert_eq!(
            out,
            vec![0x06, 0x08, 0x2b, 0x06, 0x01, 0x02, 0x01, 0x01, 0x01, 0x00]
        );
    }

    #[test]
    fn encode_oid_multibyte() {
        let mut out = Vec::new();
        enc_oid(&mut out, "1.3.6.1.2.1.33.1.4.4.1.5.1");
        assert_eq!(out[0], 0x06);
        assert_eq!(out[1] as usize, out.len() - 2);
    }
}
