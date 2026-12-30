//! Construction and the binary format of vectors (`Ash.Vector`).

use super::{Value, Vector};

const MAX_DIMENSIONS: usize = 65_535;

impl Vector {
    /// Reads a vector from a vector, a list of numbers, or the bytes of a binary or string. `None` when an
    /// item is not a number, or when there are more than 65535.
    pub fn from_value(value: &Value) -> Option<Self> {
        let items: Vec<f32> = match value {
            Value::Vector(vector) => return Some((**vector).clone()),
            Value::List(items) => {
                let item = |item: &Value| match item {
                    Value::Int(_) | Value::Float(_) => item.as_f64().map(|float| float as f32),
                    _ => None,
                };
                items.iter().map(item).collect::<Option<_>>()?
            }
            Value::Binary(bytes) => bytes.iter().map(|byte| f32::from(*byte)).collect(),
            Value::Str(text) => text.bytes().map(f32::from).collect(),
            _ => return None,
        };
        Vector::new(items)
    }
    /// `None` when there are more than 65535 dimensions, or for values that are not finite.
    pub fn new(items: Vec<f32>) -> Option<Self> {
        let valid = items.len() <= MAX_DIMENSIONS && items.iter().all(|item| item.is_finite());
        valid.then_some(Vector(items))
    }
    pub fn dimensions(&self) -> usize {
        self.0.len()
    }
    /// The format of pgvector: the dimensions and two reserved bytes, followed by big endian floats.
    pub fn to_binary(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.0.len() * 4);
        out.extend((self.0.len() as u16).to_be_bytes());
        out.extend([0, 0]);
        self.0.iter().for_each(|item| out.extend(item.to_be_bytes()));
        out
    }
    /// The reverse of [`Vector::to_binary`].
    pub fn from_binary(bytes: &[u8]) -> Option<Self> {
        let (header, data) = bytes.split_first_chunk::<4>()?;
        let dimensions = usize::from(u16::from_be_bytes([header[0], header[1]]));
        if data.len() != dimensions * 4 {
            return None;
        }
        let items =
            data.as_chunks::<4>().0.iter().map(|c| f32::from_be_bytes([c[0], c[1], c[2], c[3]]));
        Some(Vector(items.collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list;

    #[test]
    fn conversions() {
        let vector = Vector::from_value(&list![1, 2.5]).unwrap();
        assert_eq!(vector.dimensions(), 2);
        assert_eq!(vector.to_binary(), [0, 2, 0, 0, 0x3f, 0x80, 0, 0, 0x40, 0x20, 0, 0]);
        assert_eq!(Vector::from_binary(&vector.to_binary()), Some(vector));
        assert_eq!(Vector::from_binary(&[0, 2, 0, 0]), None);
        assert_eq!(Vector::from_value(&list!["a"]), None);
        assert_eq!(Vector::new(vec![0.0; 65_536]), None);
        assert_eq!(format!("{:?}", Value::from(Vector(vec![1.0]))), "Ash.Vector.new([1.0])");
    }
}
