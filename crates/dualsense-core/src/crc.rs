//! Sony PlayStation Bluetooth HID CRC-32 (IEEE 802.3, polynomial 0xEDB88320).

pub const SEED_BT_INPUT: u8 = 0xA1;
pub const SEED_BT_OUTPUT: u8 = 0xA2;
pub const SEED_BT_FEATURE_GET: u8 = 0xA3;
pub const SEED_BT_FEATURE_SET: u8 = 0x53;

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            if (c & 1) != 0 {
                c = (c >> 1) ^ 0xEDB88320;
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// Compute CRC-32 with a 1-byte HIDP header seed prepended before `data`.
#[inline]
pub fn crc32_seeded(seed: u8, data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    crc = (crc >> 8) ^ CRC_TABLE[((crc ^ seed as u32) & 0xFF) as usize];
    for &b in data {
        crc = (crc >> 8) ^ CRC_TABLE[((crc ^ b as u32) & 0xFF) as usize];
    }
    !crc
}

/// Verify that the last 4 bytes (LE u32) of `report` match `crc32_seeded(seed, &report[..len-4])`.
#[inline]
pub fn verify_crc(seed: u8, report: &[u8]) -> bool {
    if report.len() < 5 {
        return false;
    }
    let body_len = report.len() - 4;
    let expected = u32::from_le_bytes([
        report[body_len],
        report[body_len + 1],
        report[body_len + 2],
        report[body_len + 3],
    ]);
    crc32_seeded(seed, &report[..body_len]) == expected
}

/// Write the seeded CRC-32 into the last 4 bytes of `report`.
#[inline]
pub fn fill_crc(seed: u8, report: &mut [u8]) {
    if report.len() < 5 {
        return;
    }
    let body_len = report.len() - 4;
    let crc = crc32_seeded(seed, &report[..body_len]);
    let bytes = crc.to_le_bytes();
    report[body_len..].copy_from_slice(&bytes);
}
