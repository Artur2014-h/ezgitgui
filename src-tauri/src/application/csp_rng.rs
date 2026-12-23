use std::fmt;

pub const TOKEN_BYTES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CspRngError {
    Unavailable,
}

impl fmt::Display for CspRngError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("system CSPRNG is unavailable")
    }
}

impl std::error::Error for CspRngError {}

pub fn random_bytes_32() -> Result<[u8; TOKEN_BYTES], CspRngError> {
    let mut bytes = [0_u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| CspRngError::Unavailable)?;
    Ok(bytes)
}

pub fn random_hex_32() -> Result<String, CspRngError> {
    let bytes = random_bytes_32()?;
    let mut output = String::with_capacity(TOKEN_BYTES * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut output, "{byte:02x}");
    }
    Ok(output)
}

/// Opaque single-use confirmation/process token. Values stay in memory and
/// are never persisted or logged.
#[derive(Clone, PartialEq, Eq)]
pub struct ConfirmationToken {
    bytes: [u8; TOKEN_BYTES],
}

impl ConfirmationToken {
    pub fn generate() -> Result<Self, CspRngError> {
        Ok(Self {
            bytes: random_bytes_32()?,
        })
    }

    pub fn as_hex(&self) -> String {
        let mut output = String::with_capacity(TOKEN_BYTES * 2);
        for byte in self.bytes {
            use std::fmt::Write as _;
            let _ = write!(&mut output, "{byte:02x}");
        }
        output
    }

    pub fn from_hex(value: &str) -> Option<Self> {
        if value.len() != TOKEN_BYTES * 2 {
            return None;
        }
        let bytes = value.as_bytes();
        let mut decoded = [0_u8; TOKEN_BYTES];
        for index in 0..TOKEN_BYTES {
            let high = hex_value(bytes[index * 2])?;
            let low = hex_value(bytes[index * 2 + 1])?;
            decoded[index] = (high << 4) | low;
        }
        Some(Self { bytes: decoded })
    }

    pub fn constant_time_eq(&self, other: &Self) -> bool {
        let mut difference = 0_u8;
        for (left, right) in self.bytes.iter().zip(other.bytes.iter()) {
            difference |= left ^ right;
        }
        difference == 0
    }
}

impl fmt::Debug for ConfirmationToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ConfirmationToken([REDACTED])")
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Generates a 256-bit random job name with a stable, non-secret prefix.
pub fn generate_job_name() -> Result<String, CspRngError> {
    Ok(format!("EasyGitJob-{}", random_hex_32()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_hex_has_256_bits_and_is_unique() {
        let first = random_hex_32().expect("rng");
        let second = random_hex_32().expect("rng");
        assert_eq!(first.len(), 64);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn tokens_round_trip_and_compare_constant_time() {
        let token = ConfirmationToken::generate().expect("token");
        let hex = token.as_hex();
        assert_eq!(hex.len(), 64);
        let decoded = ConfirmationToken::from_hex(&hex).expect("decode");
        assert!(token.constant_time_eq(&decoded));
        let other = ConfirmationToken::generate().expect("token");
        assert!(!token.constant_time_eq(&other));
        assert!(ConfirmationToken::from_hex("zz").is_none());
        assert!(format!("{token:?}").contains("REDACTED"));
        assert!(!format!("{token:?}").contains(&hex));
    }

    #[test]
    fn job_names_are_unique_and_prefixed() {
        let first = generate_job_name().expect("job name");
        let second = generate_job_name().expect("job name");
        assert!(first.starts_with("EasyGitJob-"));
        assert_eq!(first.len(), "EasyGitJob-".len() + 64);
        assert_ne!(first, second);
    }
}
