//! 統一編號 helpers.

/// True when the text is exactly 8 ASCII digits.
pub fn is_8_digits(s: &str) -> bool {
    s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit())
}

/// 統一編號 check digit (財政部 rule, mod 5 since 2023; mod 10 numbers still pass).
pub fn checksum_ok(s: &str) -> bool {
    if !is_8_digits(s) {
        return false;
    }
    const W: [u32; 8] = [1, 2, 1, 2, 1, 2, 4, 1];
    let d: Vec<u32> = s.bytes().map(|b| (b - b'0') as u32).collect();
    let mut sum = 0;
    for i in 0..8 {
        let p = d[i] * W[i];
        let mut s = p / 10 + p % 10;
        if s >= 10 {
            s = s / 10 + s % 10;
        }
        sum += s;
    }
    if sum % 5 == 0 {
        return true;
    }
    // when the 7th digit is 7, its product 28 -> 10 may count as 1 or as 0
    d[6] == 7 && (sum - 1) % 5 == 0
}

/// A buyer number that means "no 統編" (B2C): empty, all zeros, or not 8 digits.
pub fn is_b2c_buyer(s: &str) -> bool {
    // only an all-zero 統編 is a consumer (B2C); a blank or odd one is not, and is listed in 檢核
    let t = s.trim();
    !t.is_empty() && t.bytes().all(|b| b == b'0')
}

/// A buyer 統編 that is neither a consumer's zeros nor 8 digits (blank included).
pub fn odd_buyer(s: &str) -> bool {
    !is_b2c_buyer(s) && !is_8_digits(s.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks() {
        assert!(checksum_ok("04595257")); // well-known valid number
        assert!(checksum_ok("10458575")); // 7th digit 7 case
        assert!(!checksum_ok("12345678"));
        assert!(!checksum_ok("1234567"));
        assert!(is_b2c_buyer("0000000000"));
        assert!(!is_b2c_buyer(""));
        assert!(!is_b2c_buyer("   "));
        assert!(!is_b2c_buyer("1234"));
        assert!(odd_buyer("") && odd_buyer("1234") && odd_buyer("A2345678"));
        assert!(!odd_buyer("0000000000") && !odd_buyer("04595257"));
        assert!(is_b2c_buyer("00000000"));
        assert!(!is_b2c_buyer("04595257"));
    }
}
