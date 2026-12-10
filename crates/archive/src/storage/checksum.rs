//! The two checksum algorithms supported by the pinned Aeron Archive.

/// Select the same catalog and frame checksum configured on the Aeron peer.
/// The on-disk format does not encode the algorithm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checksum {
    Crc32,
    Crc32c,
}

impl Checksum {
    pub(super) fn digest(self, bytes: &[u8]) -> u32 {
        let table = match self {
            Self::Crc32 => &CRC32,
            Self::Crc32c => &CRC32C,
        };
        !bytes.iter().fold(u32::MAX, |state, &byte| {
            (state >> 8) ^ table[(state as u8 ^ byte) as usize]
        })
    }
}

const CRC32: [u32; 256] = table(0xedb8_8320);
const CRC32C: [u32; 256] = table(0x82f6_3b78);

const fn table(polynomial: u32) -> [u32; 256] {
    let mut table = [0; 256];
    let mut index = 0;
    while index < table.len() {
        let mut entry = index as u32;
        let mut bit = 0;
        while bit < 8 {
            entry = (entry >> 1) ^ (0u32.wrapping_sub(entry & 1) & polynomial);
            bit += 1;
        }
        table[index] = entry;
        index += 1;
    }
    table
}
