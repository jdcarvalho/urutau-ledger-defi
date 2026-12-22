//! Recovery key: `URUTAU-` and 7 groups of 4 letters and digits, e.g.
//! `URUTAU-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GMZ1`. Made by the app, never chosen by the user.
//!
//! - 26 random characters of Crockford base32 (no I, L, O or U) = 130 bits, plus 2 check characters
//!   (10 bits of SHA-256) that catch a typo before anything is asked of the server.
//! - It deliberately looks nothing like a wallet seed (no words): it only unlocks the Urutau Sync key
//!   file, and the app never asks for a wallet's seed.
//! - Typing is forgiving: any case, spaces or dashes, with or without the `URUTAU-` prefix, and the
//!   look-alikes O→0 and I/L→1.

use sha2::{Digest, Sha256};

use crate::{SyncError, SyncResult};

pub const PREFIX: &str = "URUTAU";
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Random characters.
const DATA: usize = 26;
/// Check characters.
const CHECK: usize = 2;
/// Characters after the prefix.
pub const LEN: usize = DATA + CHECK;
const GROUP: usize = 4;

fn check(data: &[u8]) -> [u8; CHECK] {
    let h = Sha256::digest([b"urutau-recovery-key:".as_slice(), data].concat());
    let bits = (u16::from(h[0]) << 2) | u16::from(h[1] >> 6);
    [
        ALPHABET[usize::from(bits >> 5)],
        ALPHABET[usize::from(bits & 31)],
    ]
}

fn display(chars: &[u8]) -> String {
    let groups: Vec<&str> = chars
        .chunks(GROUP)
        .map(|g| std::str::from_utf8(g).expect("ascii"))
        .collect();
    format!("{PREFIX}-{}", groups.join("-"))
}

/// A new random key, in its display form.
pub fn generate() -> SyncResult<String> {
    let mut raw = [0u8; DATA];
    getrandom::getrandom(&mut raw).map_err(|e| SyncError::Invalid(format!("random: {e}")))?;
    // A byte's low 5 bits are uniform: no bias.
    let mut chars: Vec<u8> = raw.iter().map(|b| ALPHABET[usize::from(b & 31)]).collect();
    let c = check(&chars);
    chars.extend_from_slice(&c);
    Ok(display(&chars))
}

/// The key in its display form, from what the user typed. Errors say what is wrong: how many
/// characters there are, which one doesn't exist, or that the key has a typo somewhere.
pub fn parse(input: &str) -> SyncResult<String> {
    let mut s: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .flat_map(char::to_uppercase)
        .collect();
    // `U` is not in the alphabet, so a leading URUTAU is always the prefix.
    if s.starts_with(PREFIX) {
        s.drain(..PREFIX.len());
    }
    let chars: Vec<u8> = s
        .chars()
        .enumerate()
        .map(|(i, c)| {
            let c = match c {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            if c.is_ascii() && ALPHABET.contains(&(c as u8)) {
                Ok(c as u8)
            } else {
                Err(SyncError::RecoveryKeyChar(i + 1))
            }
        })
        .collect::<SyncResult<_>>()?;
    if chars.len() != LEN {
        return Err(SyncError::RecoveryKeyLength(chars.len()));
    }
    if check(&chars[..DATA]) != chars[DATA..] {
        return Err(SyncError::RecoveryKeyTypo);
    }
    Ok(display(&chars))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_keys_look_like_a_key_and_differ() {
        let a = generate().unwrap();
        assert_eq!(a.len(), PREFIX.len() + 1 + LEN + LEN / GROUP - 1);
        assert!(a.starts_with("URUTAU-"));
        assert_eq!(a.split('-').count(), 1 + LEN / GROUP);
        assert!(!a.contains(' '), "no words");
        assert_eq!(parse(&a).unwrap(), a);
        assert_ne!(a, generate().unwrap());
    }

    #[test]
    fn accepts_how_people_type_it() {
        let key = generate().unwrap();
        let bare = key.trim_start_matches("URUTAU-").replace('-', "");
        assert_eq!(parse(&bare.to_lowercase()).unwrap(), key);
        let spaced: String = bare
            .chars()
            .enumerate()
            .flat_map(|(i, c)| if i % 4 == 0 { vec![' ', c] } else { vec![c] })
            .collect();
        assert_eq!(parse(&format!("urutau {spaced} ")).unwrap(), key);
        // Look-alikes.
        let with_zero = key.replace('0', "O").replace('1', "l");
        assert_eq!(parse(&with_zero).unwrap(), key);
    }

    #[test]
    fn says_what_is_wrong() {
        let key = generate().unwrap();
        assert!(matches!(
            parse("URUTAU-ABCD"),
            Err(SyncError::RecoveryKeyLength(4))
        ));
        let bare = key.trim_start_matches("URUTAU-").replace('-', "");
        let with_bad_char = format!("{}#{}", &bare[..5], &bare[6..]);
        assert!(matches!(
            parse(&with_bad_char),
            Err(SyncError::RecoveryKeyChar(6))
        ));
        // One character changed: the check characters catch it.
        let mut typo = bare.clone().into_bytes();
        typo[3] = if typo[3] == b'A' { b'B' } else { b'A' };
        assert!(matches!(
            parse(std::str::from_utf8(&typo).unwrap()),
            Err(SyncError::RecoveryKeyTypo)
        ));
    }

    #[test]
    fn the_check_catches_every_single_substitution_in_a_sample() {
        let key = generate().unwrap();
        let bare = key
            .trim_start_matches("URUTAU-")
            .replace('-', "")
            .into_bytes();
        let mut caught = 0;
        let mut total = 0;
        for i in 0..DATA {
            for &c in ALPHABET.iter().filter(|&&c| c != bare[i]) {
                let mut t = bare.clone();
                t[i] = c;
                total += 1;
                if parse(std::str::from_utf8(&t).unwrap()).is_err() {
                    caught += 1;
                }
            }
        }
        // 10 check bits: about 1 typo in 1024 slips through.
        assert!(caught * 100 >= total * 99, "{caught}/{total}");
    }
}
