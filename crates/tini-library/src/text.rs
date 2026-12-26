//! Turkish-aware text folding for searching and sorting.

/// The Turkish alphabet plus q, w and x in their Latin places.
const ALPHABET: &str = "abcçdefgğhıijklmnoöpqrsştuüvwxyz";

/// Lowercase with Turkish rules: I becomes ı and İ becomes i.
fn lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'I' => out.push('ı'),
            'İ' => out.push('i'),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// A lowercase letter without its accent: é becomes e, ñ becomes n. Other characters stay.
fn base(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ß' => 's',
        'ţ' | 'ť' | 'ŧ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => c,
    }
}

/// Combining marks, which appear when an accent is stored apart from its letter.
fn is_combining(c: char) -> bool {
    ('\u{0300}'..='\u{036f}').contains(&c)
}

/// The search key: Turkish-aware lowercase, then ç ş ğ ü ö ı fold to c s g u o i and other
/// accents are stripped. `ılık`, `Ilık` and `ILIK` share a key, and so do `İstanbul`,
/// `istanbul` and `ISTANBUL`.
pub fn fold(s: &str) -> String {
    lower(s)
        .chars()
        .filter(|&c| !is_combining(c))
        .map(base)
        .collect()
}

/// The sort key: comparing two keys gives Turkish alphabet order (a b c ç d e f g ğ h ı i
/// ... s ş t u ü v y z), digits and punctuation before letters, other accents folded to
/// their base letter. Ties fall back to the original text, so the order is total.
/// Leading "the " or "a " are not stripped.
pub fn sort_key(s: &str) -> String {
    let mut key: String = lower(s)
        .chars()
        .filter(|&c| !is_combining(c))
        .map(|c| {
            let c = if ALPHABET.contains(c) { c } else { base(c) };
            match ALPHABET.chars().position(|a| a == c) {
                // Ranks live above Latin-1 so letters sort after digits and punctuation.
                Some(i) => char::from_u32(0x100 + i as u32).unwrap_or(c),
                None => c,
            }
        })
        .collect();
    key.push('\0');
    key.push_str(s);
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turkish_case_folding() {
        assert_eq!(fold("ILIK"), fold("ılık"));
        assert_eq!(fold("İstanbul"), "istanbul");
        assert_eq!(fold("ISTANBUL"), "istanbul");
        assert_eq!(fold("Çiçek Şarkı Ğ Ü Ö"), "cicek sarki g u o");
        assert_eq!(fold("Café Ñandú"), "cafe nandu");
    }

    #[test]
    fn alphabet_order() {
        let mut v = vec!["z", "ü", "u", "ş", "s", "ı", "i", "h", "ğ", "g", "ç", "c", "b", "a", "2", "10"];
        v.sort_by_key(|s| sort_key(s));
        assert_eq!(v, ["10", "2", "a", "b", "c", "ç", "g", "ğ", "h", "ı", "i", "s", "ş", "u", "ü", "z"]);
        assert!(sort_key("é") < sort_key("f"));
        assert!(sort_key("Ilık") < sort_key("İstanbul"));
    }
}
