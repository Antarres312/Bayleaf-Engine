//! How values cross between the engine and an isolated plugin: JSON values in a small binary form
//! that keeps every number exactly (a float's bits, not its text), so a plugin gives the same
//! results isolated as built in.
//!
//! Each value is a tag byte, then: nothing (null, false, true); 8 little-endian bytes (a signed or
//! unsigned whole number, or a float's bits); a 4-byte length and that many UTF-8 bytes (text); a
//! 4-byte count and that many values (a list); or a 4-byte count and that many pairs of a text and a
//! value (a map).

use serde_json::{Map, Number, Value};

const NULL: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const SIGNED: u8 = 3;
const UNSIGNED: u8 = 4;
const FLOAT: u8 = 5;
const TEXT: u8 = 6;
const LIST: u8 = 7;
const MAP: u8 = 8;

/// Deepest nesting a value read may have.
const MAX_DEPTH: usize = 128;

/// `value` in the binary form.
pub fn encode(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    put(value, &mut out);
    out
}

fn put_len(len: usize, out: &mut Vec<u8>) {
    out.extend_from_slice(&u32::try_from(len).unwrap_or(u32::MAX).to_le_bytes());
}

fn put(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.push(NULL),
        Value::Bool(false) => out.push(FALSE),
        Value::Bool(true) => out.push(TRUE),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push(SIGNED);
                out.extend_from_slice(&i.to_le_bytes());
            } else if let Some(u) = n.as_u64() {
                out.push(UNSIGNED);
                out.extend_from_slice(&u.to_le_bytes());
            } else {
                out.push(FLOAT);
                out.extend_from_slice(&n.as_f64().unwrap_or(0.0).to_bits().to_le_bytes());
            }
        }
        Value::String(text) => {
            out.push(TEXT);
            put_len(text.len(), out);
            out.extend_from_slice(text.as_bytes());
        }
        Value::Array(items) => {
            out.push(LIST);
            put_len(items.len(), out);
            for item in items {
                put(item, out);
            }
        }
        Value::Object(map) => {
            out.push(MAP);
            put_len(map.len(), out);
            for (key, item) in map {
                put_len(key.len(), out);
                out.extend_from_slice(key.as_bytes());
                put(item, out);
            }
        }
    }
}

/// The value `bytes` hold, all of them; an error for anything else.
pub fn decode(bytes: &[u8]) -> Result<Value, String> {
    let mut reader = Reader { bytes, at: 0 };
    let value = reader.value(0)?;
    if reader.at != bytes.len() {
        return Err(format!("{} bytes after the value", bytes.len() - reader.at));
    }
    Ok(value)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(count).filter(|end| *end <= self.bytes.len()).ok_or("the value ends too soon")?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn eight(&mut self) -> Result<[u8; 8], String> {
        let mut out = [0; 8];
        out.copy_from_slice(self.take(8)?);
        Ok(out)
    }

    fn len(&mut self) -> Result<usize, String> {
        let mut out = [0; 4];
        out.copy_from_slice(self.take(4)?);
        let len = u32::from_le_bytes(out) as usize;
        // Every item takes at least a byte: a count past what is left is not believed.
        if len > self.bytes.len() - self.at {
            return Err("a length runs past the value".to_owned());
        }
        Ok(len)
    }

    fn text(&mut self) -> Result<String, String> {
        let len = self.len()?;
        std::str::from_utf8(self.take(len)?).map(str::to_owned).map_err(|_| "text that is not UTF-8".to_owned())
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("values nested too deep".to_owned());
        }
        let tag = *self.take(1)?.first().ok_or("the value ends too soon")?;
        Ok(match tag {
            NULL => Value::Null,
            FALSE => Value::Bool(false),
            TRUE => Value::Bool(true),
            SIGNED => Value::from(i64::from_le_bytes(self.eight()?)),
            UNSIGNED => Value::from(u64::from_le_bytes(self.eight()?)),
            FLOAT => {
                let float = f64::from_bits(u64::from_le_bytes(self.eight()?));
                Number::from_f64(float).map_or(Value::Null, Value::Number)
            }
            TEXT => Value::String(self.text()?),
            LIST => {
                let count = self.len()?;
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.value(depth + 1)?);
                }
                Value::Array(items)
            }
            MAP => {
                let count = self.len()?;
                let mut map = Map::new();
                for _ in 0..count {
                    let key = self.text()?;
                    map.insert(key, self.value(depth + 1)?);
                }
                Value::Object(map)
            }
            other => return Err(format!("unknown tag {other}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{decode, encode};

    #[test]
    fn values_come_back_exactly_with_every_float_bit() {
        // 0.1 + 0.2 has 17 significant digits: text parsers may round it differently.
        let value = json!({"a": [1, -2, u64::MAX, 0.1 + 0.2, 1e-310, "text", null, true, false], "b": {"c": {}}});
        let back = decode(&encode(&value)).unwrap();
        assert_eq!(back, value);
        assert_eq!(back["a"][3].as_f64().unwrap().to_bits(), (0.1f64 + 0.2).to_bits());
    }

    #[test]
    fn broken_and_hostile_bytes_are_refused_without_panicking() {
        let good = encode(&json!({"list": [1, 2, 3], "text": "hello"}));
        for cut in 0..good.len() {
            assert!(decode(&good[..cut]).is_err(), "cut at {cut}");
        }
        assert!(decode(&[9]).is_err(), "unknown tag");
        assert!(decode(&[7, 255, 255, 255, 255]).is_err(), "a count past the end");
        assert!(decode(&[6, 2, 0, 0, 0, 0xff, 0xfe]).is_err(), "text that is not UTF-8");
        let deep: Vec<u8> = std::iter::repeat_n([7u8, 1, 0, 0, 0], 200).flatten().chain([0]).collect();
        assert!(decode(&deep).is_err(), "nesting past the limit");
        let mut extra = encode(&json!(1));
        extra.push(0);
        assert!(decode(&extra).is_err(), "bytes after the value");
    }
}
