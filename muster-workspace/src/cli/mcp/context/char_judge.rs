use std::ops::RangeInclusive;

use crate::cli::mcp::context::{shared_char::SharedChar, shown_as::ShownAs};

/// The most combining marks one base character keeps as themselves: enough
/// for fully pointed Hebrew and any script's stacked vowels and tones, while
/// a longer run, which can smear over other text, shows the rest as escapes.
pub const MARKS_PER_BASE: usize = 6;
/// The zero-width joiner, which joins emoji into one glyph.
const ZERO_WIDTH_JOINER: char = '\u{200d}';
/// The emoji presentation selector, which an emoji keeps before a joiner or
/// a keycap.
const EMOJI_SELECTOR: char = '\u{fe0f}';
/// The combining keycap, which makes a digit, `#` or `*` a keycap emoji.
const KEYCAP: char = '\u{20e3}';
/// What a keycap emoji is made from.
const KEYCAP_BASES: [char; 12] = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '#', '*'];
/// The skin tone modifiers, which belong to the emoji before them.
const SKIN_TONES: RangeInclusive<char> = '\u{1f3fb}'..='\u{1f3ff}';

/// Judges each character of one piece of shared text by what came before
/// it and what follows: a default-ignorable character shows as its escape
/// unless it holds an emoji together, a zero-width joiner between two
/// pictographs, or one emoji selector straight after a pictograph, or
/// after a digit, `#` or `*` and before a keycap; and a mark shows as itself
/// only on a base, at most [`MARKS_PER_BASE`] of them. A private helper of
/// [`Rendering::fitted`](super::rendering::Rendering::fitted), built with
/// [`Default`].
#[derive(Debug, Default)]
pub struct CharJudge {
    /// The marks on the current base, none when nothing before can carry one.
    marks: Option<usize>,
    /// Whether the characters before end on a pictograph, with any skin
    /// tone or selector it keeps, which a joiner can join on from.
    on_emoji: bool,
    /// Whether the character before is a digit, `#` or `*`, which a keycap
    /// can follow.
    on_keycap_base: bool,
    /// Whether the character before is a pictograph or keycap base with no
    /// selector yet, which one emoji selector may follow.
    selectable: bool,
}

impl CharJudge {
    /// How `character`, followed by the text `rest`, shows.
    pub fn judge(&mut self, character: char, rest: &str) -> ShownAs {
        let next = rest.chars().next();
        if SharedChar(character).is_default_ignorable() {
            let shown = match character {
                ZERO_WIDTH_JOINER
                    if self.on_emoji
                        && next.is_some_and(|next| SharedChar(next).is_pictographic()) =>
                {
                    ShownAs::Written
                },
                EMOJI_SELECTOR
                    if self.selectable
                        && (self.on_emoji || (self.on_keycap_base && next == Some(KEYCAP))) =>
                {
                    ShownAs::Written
                },
                _ => ShownAs::Escaped,
            };
            self.selectable = false;
            if shown == ShownAs::Escaped || character == ZERO_WIDTH_JOINER {
                self.marks = None;
                self.on_emoji = false;
                self.on_keycap_base = false;
            }
            return shown;
        }
        if SharedChar(character).is_mark() {
            self.marks = self.marks.map(|count| count + 1);
            self.on_emoji = false;
            self.on_keycap_base = false;
            self.selectable = false;
            return if self.marks.is_none_or(|count| count > MARKS_PER_BASE) {
                ShownAs::Escaped
            } else {
                ShownAs::Usual
            };
        }
        let pictograph = SharedChar(character).is_pictographic();
        self.on_emoji = pictograph || (self.on_emoji && SKIN_TONES.contains(&character));
        self.on_keycap_base = KEYCAP_BASES.contains(&character);
        self.selectable = pictograph || self.on_keycap_base;
        self.marks = SharedChar(character).is_base().then_some(0);
        ShownAs::Usual
    }
}
