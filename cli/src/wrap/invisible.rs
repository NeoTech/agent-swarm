//! Characters that a screen does not show, for the text cleaning of `coor wrap` (NeoTech/agent-swarm#448); the ranges are from the Unicode Character Database 16.0 (General Category Cf and Co, the variation selectors, the noncharacters and the Hangul fillers).

/// True when `c` shows nothing on a screen, or can hide, turn or change
/// the text next to it. `coor wrap` types such a character as a space, so
/// that the operator sees in the terminal and in the log each character
/// that the tool gets.
///
/// The list has:
/// - each character of General Category Cf (format), the tag characters
///   U+E0000-U+E007F included;
/// - each variation selector (U+180B-U+180D, U+180F, U+FE00-U+FE0F,
///   U+E0100-U+E01EF) and U+034F COMBINING GRAPHEME JOINER;
/// - the blank Hangul fillers and the Khmer inherent vowels;
/// - General Category Co (private use) and the noncharacters;
/// - plane 14 in full and the planes 4 to 13: in Unicode 16.0 they have no
///   visible character;
/// - U+FFF0-U+FFF8: not assigned, but the standard gives them the property
///   Default_Ignorable_Code_Point, so a screen can show nothing for them.
///
/// The other characters of category Cn (not assigned) in the planes 0 to 3
/// stay: a test of each needs the full table of the standard.
pub fn is_invisible(c: char) -> bool {
    let u = u32::from(c);
    matches!(
        u,
        // Cf in the Basic Multilingual Plane.
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            // Cf in plane 1.
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            // Variation selectors and the combining grapheme joiner.
            | 0x034F
            | 0x180B..=0x180D
            | 0x180F
            | 0xFE00..=0xFE0F
            // Blank Hangul fillers and Khmer inherent vowels.
            | 0x115F
            | 0x1160
            | 0x17B4
            | 0x17B5
            | 0x3164
            | 0xFFA0
            // Not assigned, but Default_Ignorable_Code_Point.
            | 0xFFF0..=0xFFF8
            // Private use (Co).
            | 0xE000..=0xF8FF
            | 0xF0000..=0x10FFFF
            // Noncharacters in the Basic Multilingual Plane.
            | 0xFDD0..=0xFDEF
            | 0xFFFE..=0xFFFF
            // Planes 4 to 14: no visible character (tags and variation
            // selectors of plane 14 included).
            | 0x40000..=0xEFFFF
    ) || (u & 0xFFFE) == 0xFFFE
}

#[cfg(test)]
mod tests {
    use super::is_invisible;

    #[test]
    fn the_characters_of_the_audit_are_invisible() {
        for c in [
            '\u{E0041}',
            '\u{E0001}',
            '\u{E007F}',
            '\u{061C}',
            '\u{00AD}',
            '\u{FE0F}',
            '\u{2066}',
            '\u{180E}',
            '\u{FFF9}',
            '\u{1D173}',
            '\u{E0100}',
            '\u{115F}',
            '\u{1160}',
            '\u{3164}',
            '\u{FFA0}',
            '\u{E000}',
            '\u{F0000}',
            '\u{10FFFD}',
            '\u{1FFFE}',
            '\u{FDD0}',
            '\u{200B}',
            '\u{202E}',
            '\u{FEFF}',
            '\u{034F}',
        ] {
            assert!(is_invisible(c), "U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn visible_text_stays() {
        for c in "Run the tests: ÅÄÖ é ß Ж 中文 한국 ٣ → ✓ ❤ 😀 𝔸 €".chars()
        {
            assert!(!is_invisible(c), "U+{:04X}", u32::from(c));
        }
    }
}
