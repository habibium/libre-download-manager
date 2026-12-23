//! A set of pieces, as peers exchange it: the first piece is the highest bit of the first byte.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bitfield {
    bytes: Vec<u8>,
    length: u32,
    count: u32,
}

impl Bitfield {
    pub fn new(length: u32) -> Self {
        Self { bytes: vec![0; length.div_ceil(8) as usize], length, count: 0 }
    }

    pub fn full(length: u32) -> Self {
        let mut all = Self::new(length);
        (0..length).for_each(|index| {
            all.set(index);
        });
        all
    }

    /// `None` unless it has the right size and no bits beyond its end.
    pub fn from_bytes(bytes: &[u8], length: u32) -> Option<Self> {
        let spare = (8 - length % 8) % 8;
        let is_clean = bytes.last().is_none_or(|last| last & ((1u16 << spare) - 1) as u8 == 0);
        (bytes.len() == length.div_ceil(8) as usize && is_clean).then(|| Self {
            bytes: bytes.to_vec(),
            length,
            count: bytes.iter().map(|byte| byte.count_ones()).sum(),
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn len(&self) -> u32 {
        self.length
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    pub fn is_full(&self) -> bool {
        self.count == self.length
    }

    pub fn get(&self, index: u32) -> bool {
        index < self.length && self.bytes[index as usize / 8] & (0x80 >> (index % 8)) != 0
    }

    /// Whether that changed anything.
    pub fn set(&mut self, index: u32) -> bool {
        let is_new = index < self.length && !self.get(index);
        if is_new {
            self.bytes[index as usize / 8] |= 0x80 >> (index % 8);
            self.count += 1;
        }
        is_new
    }

    pub fn clear(&mut self, index: u32) -> bool {
        let was_set = self.get(index);
        if was_set {
            self.bytes[index as usize / 8] &= !(0x80 >> (index % 8));
            self.count -= 1;
        }
        was_set
    }

    pub fn ones(&self) -> impl Iterator<Item = u32> + '_ {
        let bytes = self.bytes.iter().enumerate().filter(|(_, byte)| **byte != 0);
        bytes.flat_map(|(position, &byte)| {
            (0..8).filter(move |bit| byte & (0x80 >> bit) != 0).map(move |bit| position as u32 * 8 + bit)
        })
    }

    pub fn has_any_of(&self, wanted: &Self) -> bool {
        self.bytes.iter().zip(&wanted.bytes).any(|(have, want)| have & want != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_have_the_order_of_the_protocol() {
        let mut bits = Bitfield::new(10);
        assert!(bits.set(0) && bits.set(9) && !bits.set(9) && !bits.set(10));
        assert_eq!(bits.as_bytes(), [0b1000_0000, 0b0100_0000]);
        assert_eq!((bits.count(), bits.ones().collect::<Vec<_>>()), (2, vec![0, 9]));
        assert!(bits.clear(0) && !bits.clear(0) && !bits.get(0) && !bits.is_full());
        assert!(Bitfield::full(10).is_full() && Bitfield::full(10).has_any_of(&bits));
        assert!(!Bitfield::new(10).has_any_of(&bits));
    }

    #[test]
    fn only_clean_bitfields_are_accepted() {
        assert_eq!(Bitfield::from_bytes(&[0xff, 0xc0], 10), Some(Bitfield::full(10)));
        assert_eq!(Bitfield::from_bytes(&[0xff, 0xe0], 10), None);
        assert_eq!(Bitfield::from_bytes(&[0xff], 10), None);
        assert_eq!(Bitfield::from_bytes(&[0xff], 8), Some(Bitfield::full(8)));
    }
}
