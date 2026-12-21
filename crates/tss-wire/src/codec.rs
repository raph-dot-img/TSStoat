use prost::Message;
use prost::bytes::Buf as _;
use prost::encoding::{DecodeContext, decode_key, skip_field};

use crate::error::{Result, WireError};
use crate::limits::MAX_FIELDS;

/// Decodes a message, and refuses every encoding except the canonical one.
pub(crate) fn decode<M: Message + Default>(
    bytes: &[u8],
    max: usize,
    what: &'static str,
) -> Result<M> {
    if bytes.len() > max {
        return Err(WireError::TooLarge(what));
    }
    // An empty nested message costs 2 bytes here and far more once decoded.
    count_fields(bytes, what)?;
    let message = M::decode(bytes).map_err(|_| WireError::Malformed)?;
    // Compare lengths first, so that a long message is not encoded for nothing.
    if message.encoded_len() != bytes.len() || message.encode_to_vec() != bytes {
        return Err(WireError::NotCanonical);
    }
    Ok(message)
}

/// Bounds the fields of a nested message before it is decoded.
pub(crate) fn decode_check_fields(bytes: &[u8]) -> Result<()> {
    count_fields(bytes, "nested message")
}

fn count_fields(mut bytes: &[u8], what: &'static str) -> Result<()> {
    let mut fields = 0usize;
    while bytes.has_remaining() {
        fields += 1;
        if fields > MAX_FIELDS {
            return Err(WireError::TooLarge(what));
        }
        let (tag, wire_type) = decode_key(&mut bytes).map_err(|_| WireError::Malformed)?;
        skip_field(wire_type, tag, &mut bytes, DecodeContext::default())
            .map_err(|_| WireError::Malformed)?;
    }
    Ok(())
}

pub(crate) fn array<const N: usize>(bytes: &[u8], what: &'static str) -> Result<[u8; N]> {
    bytes.try_into().map_err(|_| WireError::Invalid(what))
}

pub(crate) fn bounded(len: usize, max: usize, what: &'static str) -> Result<()> {
    if len == 0 {
        Err(WireError::Missing(what))
    } else if len > max {
        Err(WireError::TooLarge(what))
    } else {
        Ok(())
    }
}
