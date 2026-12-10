use crate::store::{Result, StoreError};

const MAGIC: [u8; 4] = *b"\0PFY";
const FORMAT: u8 = 1;
const HEADER: usize = MAGIC.len() + 1 + 8;

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub(super) fn seal(update: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + update.len());
    out.extend_from_slice(&MAGIC);
    out.push(FORMAT);
    out.extend_from_slice(&fnv1a(update).to_le_bytes());
    out.extend_from_slice(update);
    out
}

pub(super) fn open(bytes: &[u8]) -> Result<&[u8]> {
    if !bytes.starts_with(&MAGIC) {
        return Ok(bytes);
    }
    if bytes.len() < HEADER {
        return Err(StoreError::InvalidData(
            "a Yrs save cut short in its header".into(),
        ));
    }
    if bytes[MAGIC.len()] != FORMAT {
        return Err(StoreError::InvalidData(format!(
            "a Yrs save of format {}, which this store does not read",
            bytes[MAGIC.len()]
        )));
    }
    let mut sum = [0u8; 8];
    sum.copy_from_slice(&bytes[MAGIC.len() + 1..HEADER]);
    let update = &bytes[HEADER..];
    if fnv1a(update) != u64::from_le_bytes(sum) {
        return Err(StoreError::InvalidData(
            "a damaged Yrs save: its checksum does not match".into(),
        ));
    }
    Ok(update)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_save_opens_to_its_update_and_any_damage_is_refused() {
        let update = b"\x01\x02some update bytes".to_vec();
        let sealed = seal(&update);
        assert_eq!(open(&sealed), Ok(update.as_slice()));
        for i in 0..sealed.len() {
            for bit in 0..8 {
                let mut damaged = sealed.clone();
                damaged[i] ^= 1 << bit;
                if i < MAGIC.len() {
                    continue;
                }
                assert!(open(&damaged).is_err(), "byte {i} bit {bit}");
            }
        }
        for cut in MAGIC.len()..sealed.len() {
            assert!(open(&sealed[..cut]).is_err(), "cut at {cut}");
        }
        assert_eq!(open(b"bare"), Ok(b"bare".as_slice()));
    }
}
