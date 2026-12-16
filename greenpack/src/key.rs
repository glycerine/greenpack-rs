//! Field keys: `Name_zidNN_clue` (or `Name__clue` in structs without zids).

/// A key split into its parts.
#[derive(Debug, PartialEq, Eq)]
pub struct Key<'a> {
    pub name: &'a [u8],
    /// None for the `Name__clue` form.
    pub zid: Option<u64>,
    pub clue: &'a [u8],
}

/// Parses a key exactly as Go's `fmt.Sprintf("%s_zid%02d_%s")` (or
/// `"%s__%s"`) would have formatted it: the zid has at least two digits
/// and no extra leading zeros; the clue is three of `[a-z0-9]`; the name is
/// non-empty `[A-Za-z0-9_]`. The key is parsed from the right, so the name
/// may contain underscores. None if the key is malformed.
pub fn parse_key(key: &[u8]) -> Option<Key<'_>> {
    let p = key.iter().rposition(|&c| c == b'_')?;
    let (head, clue) = (&key[..p], &key[p + 1..]);
    if clue.len() != 3 || !clue.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return None;
    }
    let (name, zid) = if let Some(name) = head.strip_suffix(b"_") {
        (name, None)
    } else {
        let q = head.iter().rposition(|&c| c == b'_')?;
        let digits = head[q + 1..].strip_prefix(b"zid")?;
        if digits.len() < 2 || (digits.len() > 2 && digits[0] == b'0') {
            return None;
        }
        let mut z: u64 = 0;
        for &d in digits {
            if !d.is_ascii_digit() {
                return None;
            }
            z = z.checked_mul(10)?.checked_add((d - b'0') as u64)?;
        }
        (&head[..q], Some(z))
    };
    if name.is_empty() || !name.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_') {
        return None;
    }
    Some(Key { name, zid, clue })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        let k = parse_key(b"BankID_zid05_ary").unwrap();
        assert_eq!((k.name, k.zid, k.clue), (&b"BankID"[..], Some(5), &b"ary"[..]));
        assert_eq!(parse_key(b"A_zid100_u08").unwrap().zid, Some(100));
        assert_eq!(parse_key(b"My_Field_zid03_u08").unwrap().name, b"My_Field");
        let k = parse_key(b"Name__str").unwrap();
        assert_eq!((k.name, k.zid), (&b"Name"[..], None));
        for bad in [
            &b"A_zid5_u08"[..],               // one digit
            b"A_zid005_u08",                  // extra leading zero
            b"A_zid0x_u08",                   // not a digit
            b"A_zid00_U08",                   // clue case
            b"A_zid00_u8",                    // clue length
            b"_zid00_u08",                    // empty name
            b"A-B_zid00_u08",                 // name character
            b"A_zid99999999999999999999_u08", // overflow
            b"Azid00_u08",
            b"",
        ] {
            assert!(parse_key(bad).is_none(), "{:?}", core::str::from_utf8(bad));
        }
        assert!(parse_key(b"A_zid100_u08").is_some());
    }
}
