//! Reading and writing CBOR values: integer-keyed maps read strictly, and small typed helpers.

use ciborium::Value;
use cy_model::{DeviceTag, Hlc, ItemId, SecretBytes, SecretString};

use super::DecodeError;

pub fn int(n: u64) -> Value {
    Value::Integer(n.into())
}

/// A map with small unsigned integer keys; each field is taken out once.
pub struct Fields(Vec<(u64, Value)>);

impl Fields {
    /// Reads a map whose keys are all of `required` and any of `optional`, each at most once;
    /// any other key is an error.
    pub fn read(value: Value, required: &[u64], optional: &[u64]) -> Result<Self, DecodeError> {
        let Value::Map(pairs) = value else {
            return Err(DecodeError::Malformed);
        };
        if pairs.len() > required.len() + optional.len() {
            return Err(DecodeError::Malformed);
        }
        let mut fields: Vec<(u64, Value)> = Vec::with_capacity(pairs.len());
        for (key, value) in pairs {
            let key = uint(&key)?;
            let known = required.contains(&key) || optional.contains(&key);
            if !known || fields.iter().any(|(seen, _)| *seen == key) {
                return Err(DecodeError::Malformed);
            }
            fields.push((key, value));
        }
        if required
            .iter()
            .all(|key| fields.iter().any(|(seen, _)| seen == key))
        {
            Ok(Self(fields))
        } else {
            Err(DecodeError::Malformed)
        }
    }

    /// The value under `key`, which [`Fields::read`] made sure is there.
    pub fn take(&mut self, key: u64) -> Result<Value, DecodeError> {
        self.take_optional(key).ok_or(DecodeError::Malformed)
    }

    /// The value under `key`, if the map had it.
    pub fn take_optional(&mut self, key: u64) -> Option<Value> {
        let index = self.0.iter().position(|(seen, _)| *seen == key)?;
        Some(self.0.swap_remove(index).1)
    }
}

pub fn uint(value: &Value) -> Result<u64, DecodeError> {
    match value {
        Value::Integer(n) => u64::try_from(*n).map_err(|_| DecodeError::Malformed),
        _ => Err(DecodeError::Malformed),
    }
}

pub fn small<T: TryFrom<u64>>(value: &Value) -> Result<T, DecodeError> {
    T::try_from(uint(value)?).map_err(|_| DecodeError::Malformed)
}

pub fn boolean(value: &Value) -> Result<bool, DecodeError> {
    match value {
        Value::Bool(flag) => Ok(*flag),
        _ => Err(DecodeError::Malformed),
    }
}

/// A byte string of exactly `N` bytes.
pub fn fixed<const N: usize>(value: &Value) -> Result<[u8; N], DecodeError> {
    match value {
        Value::Bytes(bytes) => bytes
            .as_slice()
            .try_into()
            .map_err(|_| DecodeError::Malformed),
        _ => Err(DecodeError::Malformed),
    }
}

pub fn bytes(value: Value) -> Result<Vec<u8>, DecodeError> {
    match value {
        Value::Bytes(bytes) => Ok(bytes),
        _ => Err(DecodeError::Malformed),
    }
}

pub fn text(value: Value) -> Result<String, DecodeError> {
    match value {
        Value::Text(text) => Ok(text),
        _ => Err(DecodeError::Malformed),
    }
}

/// An array of at most `max` values.
pub fn array(value: Value, max: usize) -> Result<Vec<Value>, DecodeError> {
    match value {
        Value::Array(values) if values.len() <= max => Ok(values),
        Value::Array(_) => Err(DecodeError::TooMany),
        _ => Err(DecodeError::Malformed),
    }
}

pub fn secret_text(value: Value) -> Result<SecretString, DecodeError> {
    text(value).map(SecretString::new)
}

pub fn secret_bytes(value: Value) -> Result<SecretBytes, DecodeError> {
    bytes(value).map(SecretBytes::new)
}

pub fn secret_text_value(text: &SecretString) -> Value {
    Value::Text(text.expose().to_owned())
}

pub fn item_id(value: &Value) -> Result<ItemId, DecodeError> {
    fixed(value).map(ItemId::from_bytes)
}

pub fn id_value(id: ItemId) -> Value {
    Value::Bytes(id.as_bytes().to_vec())
}

/// A stamp as `[wall_ms, counter, device]`.
pub fn hlc_value(hlc: Hlc) -> Value {
    Value::Array(vec![
        int(hlc.wall_ms()),
        int(u64::from(hlc.counter())),
        Value::Bytes(hlc.device().0.to_vec()),
    ])
}

pub fn hlc(value: Value) -> Result<Hlc, DecodeError> {
    let parts = array(value, 3)?;
    let [wall_ms, counter, device] = parts.as_slice() else {
        return Err(DecodeError::Malformed);
    };
    Ok(Hlc::new(
        uint(wall_ms)?,
        small(counter)?,
        DeviceTag(fixed(device)?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_refuse_unknown_repeated_and_missing_keys() {
        let map = |pairs: Vec<(u64, u64)>| {
            Value::Map(pairs.into_iter().map(|(k, v)| (int(k), int(v))).collect())
        };

        assert!(Fields::read(map(vec![(1, 1)]), &[1], &[2]).is_ok());
        assert!(Fields::read(map(vec![(1, 1), (2, 2)]), &[1], &[2]).is_ok());
        assert!(Fields::read(map(vec![(3, 1)]), &[1], &[3]).is_err());
        assert!(Fields::read(map(vec![(1, 1), (1, 1)]), &[1], &[2]).is_err());
        assert!(Fields::read(map(vec![(1, 1), (4, 1)]), &[1], &[2]).is_err());
        assert!(Fields::read(map(vec![(1, 1), (2, 2), (3, 3)]), &[1], &[2]).is_err());
        assert!(Fields::read(int(1), &[1], &[]).is_err());
        let text_key = Value::Map(vec![(Value::Text("a".into()), int(1))]);
        assert!(Fields::read(text_key, &[], &[1]).is_err());
    }

    #[test]
    fn typed_helpers_refuse_other_kinds() {
        let text_value = Value::Text("a".into());

        assert!(uint(&text_value).is_err());
        assert!(uint(&Value::Integer((-1).into())).is_err());
        assert!(small::<u16>(&int(70_000)).is_err());
        assert!(boolean(&int(1)).is_err());
        assert!(fixed::<2>(&Value::Bytes(vec![1])).is_err());
        assert!(fixed::<2>(&text_value).is_err());
        assert!(bytes(text_value.clone()).is_err());
        assert!(text(int(1)).is_err());
        assert_eq!(
            array(Value::Array(vec![int(1); 3]), 2),
            Err(DecodeError::TooMany)
        );
        assert!(array(int(1), 2).is_err());
        assert!(hlc(Value::Array(vec![int(1), int(2)])).is_err());
    }
}
