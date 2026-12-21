use zeroize::{Zeroize as _, Zeroizing};

use crate::error::{Result, WireError};
use crate::limits::{MAX_CONTENT, MIN_CONTENT};

const MARKER: u8 = 0x80;

/// Size of the smallest tier for `len` bytes of content and the marker.
fn tier(len: usize) -> usize {
    (len + 1).next_power_of_two().max(MIN_CONTENT)
}

pub(crate) fn pad(mut content: Vec<u8>) -> Result<Zeroizing<Vec<u8>>> {
    if content.len() >= MAX_CONTENT {
        content.zeroize();
        return Err(WireError::TooLarge("content"));
    }
    let mut out = Zeroizing::new(Vec::with_capacity(tier(content.len())));
    out.extend_from_slice(&content);
    out.push(MARKER);
    out.resize(tier(content.len()), 0);
    content.zeroize();
    Ok(out)
}

pub(crate) fn unpad(padded: &[u8]) -> Result<&[u8]> {
    if padded.len() > MAX_CONTENT {
        return Err(WireError::TooLarge("content"));
    }
    let end = padded
        .iter()
        .rposition(|&b| b != 0)
        .ok_or(WireError::Padding)?;
    if padded[end] != MARKER || tier(end) != padded.len() {
        return Err(WireError::Padding);
    }
    Ok(&padded[..end])
}

/// Size of a file after padding: the Padmé function, with a minimum of 1 KiB.
/// The result is never under `len`.
pub fn padded_file_len(len: u64) -> u64 {
    if len <= 1_024 {
        return 1_024;
    }
    let exponent = len.ilog2();
    let mantissa_bits = exponent.ilog2() + 1;
    let mask = (1u64 << (exponent - mantissa_bits)) - 1;
    len.checked_add(mask).map_or(len, |sum| sum & !mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_at_their_edges() {
        for (len, expected) in [(0, 256), (255, 256), (256, 512), (1_023, 1_024)] {
            let padded = pad(vec![7; len]).unwrap();
            assert_eq!(padded.len(), expected);
            assert_eq!(unpad(&padded).unwrap(), vec![7; len]);
        }
        assert_eq!(pad(vec![0; MAX_CONTENT - 1]).unwrap().len(), MAX_CONTENT);
        assert_eq!(
            pad(vec![0; MAX_CONTENT]),
            Err(WireError::TooLarge("content"))
        );
    }

    #[test]
    fn content_that_looks_like_padding_survives() {
        for content in [vec![0x80], vec![0x80, 0, 0], vec![0; 40]] {
            assert_eq!(unpad(&pad(content.clone()).unwrap()).unwrap(), content);
        }
    }

    #[test]
    fn refuses_wrong_padding() {
        let mut oversized = pad(vec![1; 10]).unwrap().to_vec();
        oversized.resize(512, 0);
        for bad in [
            vec![],
            vec![0; 256],
            vec![1; 256],
            vec![0x80; 255],
            oversized,
        ] {
            assert_eq!(unpad(&bad), Err(WireError::Padding));
        }
        assert!(unpad(&vec![0x80; MAX_CONTENT + 1]).is_err());
    }

    #[test]
    fn file_padding_is_monotonic_and_cheap() {
        assert_eq!(padded_file_len(0), 1_024);
        assert_eq!(padded_file_len(1_025), 1_088);
        assert_eq!(padded_file_len(19_000_000), 19_398_656);
        let mut previous = 0;
        for len in (1_024..200_000).step_by(37) {
            let padded = padded_file_len(len);
            assert!(padded >= len && padded >= previous);
            assert!((padded - len) * 100 <= len * 12, "{len} -> {padded}");
            assert_eq!(padded_file_len(padded), padded);
            previous = padded;
        }
        assert_eq!(padded_file_len(u64::MAX), u64::MAX);
    }
}
