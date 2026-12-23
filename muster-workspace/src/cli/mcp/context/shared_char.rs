use std::ops::RangeInclusive;

use muster_domain::value::steers_the_terminal;
use unicode_properties::{GeneralCategory, UnicodeEmoji, UnicodeGeneralCategory};

/// Unicode's Default_Ignorable_Code_Point ranges, as of Unicode 16: what a
/// renderer draws as nothing when it has no use for it. Each shows as its
/// escape, but for [`ZERO_WIDTH_JOINER`] inside an emoji sequence.
const DEFAULT_IGNORABLE: [RangeInclusive<char>; 17] = [
    '\u{ad}'..='\u{ad}',
    '\u{34f}'..='\u{34f}',
    '\u{61c}'..='\u{61c}',
    '\u{115f}'..='\u{1160}',
    '\u{17b4}'..='\u{17b5}',
    '\u{180b}'..='\u{180f}',
    '\u{200b}'..='\u{200f}',
    '\u{202a}'..='\u{202e}',
    '\u{2060}'..='\u{206f}',
    '\u{3164}'..='\u{3164}',
    '\u{fe00}'..='\u{fe0f}',
    '\u{feff}'..='\u{feff}',
    '\u{ffa0}'..='\u{ffa0}',
    '\u{fff0}'..='\u{fff8}',
    '\u{1bca0}'..='\u{1bca3}',
    '\u{1d173}'..='\u{1d17a}',
    '\u{e0000}'..='\u{e0fff}',
];
/// The hair components, which an emoji sequence joins like pictographs.
const HAIR: RangeInclusive<char> = '\u{1f9b0}'..='\u{1f9b3}';
/// The angle brackets, which shared text always shows as escapes.
pub const ANGLES: [char; 2] = ['<', '>'];
/// The blank braille pattern, a symbol that shows as blank space.
pub const BRAILLE_BLANK: char = '\u{2800}';
/// The one space a quoted string shows as itself.
const SPACE: char = ' ';

/// One character of a piece of shared text.
#[derive(Clone, Copy, Debug)]
pub(super) struct SharedChar(pub(super) char);

impl SharedChar {
    /// Whether it is Default_Ignorable_Code_Point.
    pub(super) fn is_default_ignorable(self) -> bool {
        DEFAULT_IGNORABLE
            .iter()
            .any(|ignorable| ignorable.contains(&self.0))
    }

    /// Whether it is a pictograph an emoji sequence joins: an emoji
    /// that is no emoji component, which leaves out the digits, `#`, `*`, skin
    /// tones and regional indicators, or a hair component. It stands for
    /// Extended_Pictographic, which `unicode-properties` does not carry, short
    /// of its reserved code points.
    pub(super) fn is_pictographic(self) -> bool {
        self.0.is_emoji_char() && (!self.0.is_emoji_component() || HAIR.contains(&self.0))
    }

    /// Whether it is a combining mark, drawn on the character before it.
    pub(super) fn is_mark(self) -> bool {
        matches!(
            self.0.general_category(),
            GeneralCategory::NonspacingMark | GeneralCategory::EnclosingMark
        )
    }

    /// Whether it has no meaning or glyph anyone agreed on: unassigned,
    /// or for private use, so it shows as nothing or as anything.
    pub(super) fn is_unknown(self) -> bool {
        matches!(
            self.0.general_category(),
            GeneralCategory::Unassigned | GeneralCategory::PrivateUse
        )
    }

    /// Whether it shows as itself and can carry the marks after it:
    /// not blank, not unknown, and escaped by no rendering.
    pub(super) fn is_base(self) -> bool {
        !self.0.is_whitespace()
            && self.0 != BRAILLE_BLANK
            && !self.is_unknown()
            && !steers_the_terminal(self.0)
            && !ANGLES.contains(&self.0)
    }

    /// Whether it shows as blank space inside a quoted string, where
    /// it could hide where the string ends: a space other than the plain one,
    /// or the blank braille pattern. What shows as nothing is a format or
    /// control character, which [`steers_the_terminal`] owns, an unknown
    /// character, or a default-ignorable one or a mark, which the
    /// [`CharJudge`](super::char_judge::CharJudge) judges.
    pub(super) fn blanks_in_a_string(self) -> bool {
        self.0 == BRAILLE_BLANK
            || (self.0.general_category() == GeneralCategory::SpaceSeparator && self.0 != SPACE)
    }
}
