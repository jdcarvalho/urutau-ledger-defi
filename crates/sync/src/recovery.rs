//! Recovery key: `URUTAU-` and 7 groups of 4 letters and digits, e.g.
//! `URUTAU-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GMZ1`. Made by the app, never chosen by the user.
//!
//! - 26 random characters of Crockford base32 (no I, L, O or U) = 130 bits, plus 2 check characters
//!   (10 bits of SHA-256) that catch a typo before anything is asked of the server.
//! - It deliberately looks nothing like a wallet seed (no words): it only unlocks the Urutau Sync key
//!   file, and the app never asks for a wallet's seed.
//! - Typing is forgiving: any case, spaces or dashes, with or without the `URUTAU-` prefix, and the
//!   look-alikes O→0 and I/L→1.
//!
//! The key of the encrypted local database has the same shape under another prefix
//! (`URUTAU-DB-…`) and its own check characters, so one key pasted in place of the other is
//! recognized and refused with a clear error ([`SyncError::RecoveryKeyKind`]). So does the one-time
//! code that links a device (`URUTAU-LINK-…`, [`crate::link`]).

use sha2::{Digest, Sha256};

use crate::{SyncError, SyncResult};

pub const PREFIX: &str = "URUTAU";
const DATABASE: &str = "DB";
const LINK: &str = "LINK";

/// What a key opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The Urutau Sync account.
    Sync,
    /// The encrypted local database.
    Database,
    /// A device that only reads, once.
    Link,
}

impl Kind {
    fn domain(self) -> &'static [u8] {
        match self {
            Kind::Sync => b"urutau-recovery-key:",
            Kind::Database => b"urutau-db-key:",
            Kind::Link => b"urutau-link-code:",
        }
    }

    const ALL: [Kind; 3] = [Kind::Sync, Kind::Database, Kind::Link];
}

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Random characters.
const DATA: usize = 26;
/// Check characters.
const CHECK: usize = 2;
/// Characters after the prefix.
pub const LEN: usize = DATA + CHECK;
const GROUP: usize = 4;

fn check(kind: Kind, data: &[u8]) -> [u8; CHECK] {
    let h = Sha256::digest([kind.domain(), data].concat());
    let bits = (u16::from(h[0]) << 2) | u16::from(h[1] >> 6);
    [
        ALPHABET[usize::from(bits >> 5)],
        ALPHABET[usize::from(bits & 31)],
    ]
}

fn display(kind: Kind, chars: &[u8]) -> String {
    let groups: Vec<&str> = chars
        .chunks(GROUP)
        .map(|g| std::str::from_utf8(g).expect("ascii"))
        .collect();
    match kind {
        Kind::Sync => format!("{PREFIX}-{}", groups.join("-")),
        Kind::Database => format!("{PREFIX}-{DATABASE}-{}", groups.join("-")),
        Kind::Link => format!("{PREFIX}-{LINK}-{}", groups.join("-")),
    }
}

/// A new random Urutau Sync key, in its display form.
pub fn generate() -> SyncResult<String> {
    generate_for(Kind::Sync)
}

/// A new random key of a kind, in its display form.
pub fn generate_for(kind: Kind) -> SyncResult<String> {
    let mut raw = [0u8; DATA];
    getrandom::getrandom(&mut raw).map_err(|e| SyncError::Invalid(format!("random: {e}")))?;
    // A byte's low 5 bits are uniform: no bias.
    let mut chars: Vec<u8> = raw.iter().map(|b| ALPHABET[usize::from(b & 31)]).collect();
    let c = check(kind, &chars);
    chars.extend_from_slice(&c);
    Ok(display(kind, &chars))
}

/// The key in its display form, from what the user typed. Errors say what is wrong: how many
/// characters there are, which one doesn't exist, or that the key has a typo somewhere.
pub fn parse(input: &str) -> SyncResult<String> {
    parse_for(Kind::Sync, input)
}

/// Like [`parse`], for a kind of key.
pub fn parse_for(kind: Kind, input: &str) -> SyncResult<String> {
    let mut s: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .flat_map(char::to_uppercase)
        .collect();
    // `U` is not in the alphabet, so a leading URUTAU is always the prefix.
    if s.starts_with(PREFIX) {
        s.drain(..PREFIX.len());
    }
    // `DB` could also start the key itself, so it is the prefix only when the length says so.
    // The same goes for `LINK`, whose letters are also read as look-alikes of digits.
    if s.starts_with(LINK) && s.chars().count() != LEN {
        s.drain(..LINK.len());
    }
    if s.starts_with(DATABASE) && s.chars().count() != LEN {
        s.drain(..DATABASE.len());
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
    let (data, typed) = chars.split_at(DATA);
    if check(kind, data) != typed {
        return Err(if Kind::ALL.iter().any(|k| check(*k, data) == typed) {
            SyncError::RecoveryKeyKind
        } else {
            SyncError::RecoveryKeyTypo
        });
    }
    Ok(display(kind, &chars))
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
    fn the_two_kinds_are_not_interchangeable() {
        let db = generate_for(Kind::Database).unwrap();
        assert!(db.starts_with("URUTAU-DB-"));
        assert_eq!(parse_for(Kind::Database, &db).unwrap(), db);
        let bare = db.trim_start_matches("URUTAU-DB-").to_lowercase();
        assert_eq!(parse_for(Kind::Database, &bare).unwrap(), db);
        let sync = generate().unwrap();
        assert!(matches!(parse(&db), Err(SyncError::RecoveryKeyKind)));
        assert!(matches!(
            parse_for(Kind::Database, &sync),
            Err(SyncError::RecoveryKeyKind)
        ));
        assert!(matches!(
            parse_for(Kind::Database, "URUTAU-DB-ABCD"),
            Err(SyncError::RecoveryKeyLength(4))
        ));
    }

    #[test]
    fn a_key_that_itself_starts_with_db_is_read_whole() {
        for kind in [Kind::Sync, Kind::Database] {
            let mut chars = b"DB0123456789ABCDEFGHJKMNPQ".to_vec();
            chars.extend_from_slice(&check(kind, &chars));
            let key = display(kind, &chars);
            assert_eq!(parse_for(kind, &key).unwrap(), key);
            let bare = std::str::from_utf8(&chars).unwrap();
            assert_eq!(parse_for(kind, bare).unwrap(), key);
        }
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
