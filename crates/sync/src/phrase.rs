//! Recovery phrase: 12 words drawn at random from the BIP-39 Portuguese list (2048 words, no
//! accents, the first four letters of each word are unique). 12 × 11 bits = 132 bits of entropy,
//! made by the app, never chosen by the user.
//!
//! It is **not** a wallet seed: it only unlocks the Urutau Sync key file. The UI must say so, so
//! nobody types a wallet's seed here or mistakes this phrase for one.

use std::sync::OnceLock;

use crate::{SyncError, SyncResult};

pub const WORDS: usize = 12;
const LIST_LEN: usize = 2048;

fn list() -> &'static [&'static str] {
    static LIST: OnceLock<Vec<&'static str>> = OnceLock::new();
    LIST.get_or_init(|| {
        let words: Vec<&str> = include_str!("wordlist_pt.txt")
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        assert_eq!(words.len(), LIST_LEN, "wordlist must have 2048 words");
        words
    })
}

/// A new random phrase, words separated by single spaces.
pub fn generate() -> SyncResult<String> {
    let mut raw = [0u8; WORDS * 2];
    getrandom::getrandom(&mut raw).map_err(|e| SyncError::Invalid(format!("random: {e}")))?;
    let words: Vec<&str> = raw
        .chunks(2)
        .map(|c| list()[(u16::from_le_bytes([c[0], c[1]]) as usize) & (LIST_LEN - 1)])
        .collect();
    Ok(words.join(" "))
}

/// Folds what people type into the list's form: lower case, no accents.
fn fold(word: &str) -> String {
    word.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

fn lookup(word: &str) -> Option<&'static str> {
    let w = fold(word);
    let l = list();
    if let Ok(i) = l.binary_search(&w.as_str()) {
        return Some(l[i]);
    }
    // The first four letters identify a word.
    if w.chars().count() >= 4 {
        let prefix: String = w.chars().take(4).collect();
        let matches: Vec<&str> = l
            .iter()
            .copied()
            .filter(|x| x.starts_with(&prefix))
            .collect();
        if let [only] = matches.as_slice() {
            if only.starts_with(&w) {
                return Some(only);
            }
        }
    }
    None
}

/// The canonical phrase from what the user typed: any case, accents, extra spaces, commas or line
/// breaks, and words shortened to their first four letters. Errors say which word is wrong.
pub fn parse(input: &str) -> SyncResult<String> {
    let typed: Vec<&str> = input
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|w| !w.is_empty())
        .collect();
    if typed.len() != WORDS {
        return Err(SyncError::PhraseLength(typed.len()));
    }
    let words = typed
        .iter()
        .enumerate()
        .map(|(i, w)| lookup(w).ok_or(SyncError::PhraseWord(i + 1)))
        .collect::<SyncResult<Vec<_>>>()?;
    Ok(words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_sorted_unique_ascii_with_unique_prefixes() {
        let l = list();
        assert!(l.windows(2).all(|w| w[0] < w[1]));
        assert!(l.iter().all(|w| w.chars().all(|c| c.is_ascii_lowercase())));
        let prefixes: std::collections::HashSet<String> =
            l.iter().map(|w| w.chars().take(4).collect()).collect();
        assert_eq!(prefixes.len(), LIST_LEN);
        assert_eq!((l[0], l[LIST_LEN - 1]), ("abacate", "zumbido"));
    }

    #[test]
    fn generated_phrases_have_12_known_words_and_differ() {
        let a = generate().unwrap();
        assert_eq!(a.split(' ').count(), WORDS);
        assert_eq!(parse(&a).unwrap(), a);
        assert_ne!(a, generate().unwrap());
    }

    #[test]
    fn accepts_how_people_type_it() {
        let canonical =
            "abacate abaixo abalar abater abduzir abelha aberto abismo zebu zelador zombar zumbido";
        let typed = " Abacate, ABAIXO abalar\nabat abdu abélha aberto abis zebu zela zomb zumbido ";
        assert_eq!(parse(typed).unwrap(), canonical);
    }

    #[test]
    fn says_which_word_is_wrong_or_how_many_are_missing() {
        let p =
            "abacate abaixo abalar abater abduzir abelha aberto abismo zebu zelador zombar zzzz";
        assert!(matches!(parse(p), Err(SyncError::PhraseWord(12))));
        assert!(matches!(
            parse("abacate abaixo"),
            Err(SyncError::PhraseLength(2))
        ));
        // A prefix shorter than four letters is ambiguous.
        let p = "aba abaixo abalar abater abduzir abelha aberto abismo zebu zelador zombar zumbido";
        assert!(matches!(parse(p), Err(SyncError::PhraseWord(1))));
    }
}
