//! Random numbers from the system.

pub fn bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("every supported system has a source of random numbers");
    bytes
}

/// From 0 to `limit - 1`, or 0.
pub fn below(limit: usize) -> usize {
    (u64::from_ne_bytes(bytes()) % limit.max(1) as u64) as usize
}
