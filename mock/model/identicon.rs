use super::query::normalized;

pub const GRID: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identicon {
    pub cells: [[bool; GRID]; GRID],
}

fn hash_query(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in text.as_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let mut z = hash.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Identicon {
    pub fn for_query(query: &str) -> Self {
        let hash = hash_query(normalized(query));
        let mut cells = [[false; GRID]; GRID];
        let mut any = false;
        for row in 0..GRID {
            for col in 0..3 {
                let bit = (hash >> (row * 3 + col)) & 1 == 1;
                cells[row][col] = bit;
                cells[row][GRID - 1 - col] = bit;
                any |= bit;
            }
        }
        if !any {
            cells[2][2] = true;
        }
        Self { cells }
    }
}
