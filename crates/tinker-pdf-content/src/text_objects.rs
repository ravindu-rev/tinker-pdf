//! What a device gathers of a text object until it ends.

use core::mem;

/// What a device gathers of the text object open until its `ET`, when 9.3.6 has the
/// glyphs shown in a clipping mode join the clip, all of them at once.
///
/// Text objects do not nest (9.4.1), and a second `BT` goes on with the one open.
/// But another stream may run while one is: the group of the soft mask a `gs` sets,
/// or the procedure of a Type 3 glyph. Its text objects are its own, so what was
/// gathered around one waits until that has ended: at its `ET`, or, where it has
/// none, at the `Q` or the end of the stream that closes it and with it lets go of
/// what it gathered.
///
/// A device tells it what it hears, [`TextObjects::enter`] and
/// [`TextObjects::leave`] of a form and of a mask's group: the interpreter saves and
/// restores the state around a procedure.
///
/// ```
/// use tinker_pdf_content::TextObjects;
///
/// let mut shown: TextObjects<Vec<char>> = TextObjects::default();
/// shown.begin();
/// shown.gathered().push('a');
/// // A glyph's procedure, which shows text itself.
/// shown.save();
/// shown.begin();
/// shown.gathered().push('b');
/// assert_eq!(shown.end(), ['b']);
/// shown.restore();
/// shown.gathered().push('c');
/// assert_eq!(shown.end(), ['a', 'c']);
/// ```
#[derive(Clone, Debug, Default)]
pub struct TextObjects<T> {
    gathered: T,
    /// How many `BT` are open.
    open: u32,
    saves: Vec<Saved>,
    /// Saves past [`MAX_SAVES`], whose restores close nothing.
    unrecorded: usize,
    around: Vec<Around<T>>,
}

/// How many saves and streams are told apart. The interpreter refuses `q` past 64
/// and streams past [`crate::MAX_FORM_DEPTH`], so none it runs reaches this; it only
/// keeps a bracket imbalance from growing the list.
const MAX_SAVES: usize = 1 << 11;

/// A save, or a stream begun: how many `BT` were open there.
#[derive(Clone, Copy, Debug)]
struct Saved {
    open: u32,
    is_stream: bool,
}

/// What was gathered where a text object began: how many `BT` and how many saves were
/// open.
#[derive(Clone, Debug)]
struct Around<T> {
    gathered: T,
    open: u32,
    saves: usize,
}

impl<T: Default> TextObjects<T> {
    /// What is gathered of the text object open, or of what is shown outside every
    /// one, which an `ET` with nothing else to end takes.
    pub fn gathered(&mut self) -> &mut T {
        &mut self.gathered
    }

    /// Whether a text object is open, of the stream at hand or of one around it.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open > 0
    }

    /// `BT`.
    pub fn begin(&mut self) {
        let saves = self.saves.len();
        // Of the stream whose own is open, it is no new one.
        if self.around.last().is_none_or(|around| saves > around.saves) {
            self.around.push(Around {
                gathered: mem::take(&mut self.gathered),
                open: self.open,
                saves,
            });
        }
        self.open = self.open.saturating_add(1);
    }

    /// `ET`: what was gathered of the text object it ends.
    pub fn end(&mut self) -> T {
        let gathered = mem::take(&mut self.gathered);
        self.close_to(self.open.saturating_sub(1));
        gathered
    }

    /// `q`.
    pub fn save(&mut self) {
        self.saved(false);
    }

    /// `Q`: a text object begun since the `q` has ended.
    pub fn restore(&mut self) {
        if self.unrecorded > 0 {
            self.unrecorded -= 1;
        } else if let Some(&Saved {
            open,
            is_stream: false,
        }) = self.saves.last()
        {
            self.saves.pop();
            self.close_to(open);
        }
    }

    /// A form or a mask's group begins.
    pub fn enter(&mut self) {
        self.saved(true);
    }

    /// The one that began last ends, and with it a text object it left open and a
    /// save it did not restore.
    pub fn leave(&mut self) {
        if self.unrecorded > 0 {
            self.unrecorded -= 1;
            return;
        }
        while let Some(Saved { open, is_stream }) = self.saves.pop() {
            self.close_to(open);
            if is_stream {
                return;
            }
        }
    }

    fn saved(&mut self, is_stream: bool) {
        if self.saves.len() < MAX_SAVES {
            let open = self.open;
            self.saves.push(Saved { open, is_stream });
        } else {
            self.unrecorded = self.unrecorded.saturating_add(1);
        }
    }

    /// Closes the text objects past the first `open` `BT`.
    fn close_to(&mut self, open: u32) {
        self.open = self.open.min(open);
        while self.around.last().is_some_and(|last| last.open >= open) {
            if let Some(around) = self.around.pop() {
                self.gathered = around.gathered;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `events`: `(` and `)` for `BT` and `ET`, `q` and `Q`, `[` and `]` round a
    /// stream, and any other letter shown. What each `ET` took.
    fn taken(events: &str) -> Vec<String> {
        let mut objects: TextObjects<String> = TextObjects::default();
        let mut taken = Vec::new();
        for event in events.chars() {
            match event {
                '(' => objects.begin(),
                ')' => taken.push(objects.end()),
                'q' => objects.save(),
                'Q' => objects.restore(),
                '[' => objects.enter(),
                ']' => objects.leave(),
                shown => objects.gathered().push(shown),
            }
        }
        assert!(objects.around.len() <= objects.saves.len() + 1);
        taken
    }

    /// Each text object's `ET` takes what was shown in it, whatever ran while it was
    /// open and however that ended; and what is outside every one stays there.
    #[test]
    fn each_end_takes_what_its_own_text_object_showed() {
        for (events, wanted) in [
            ("(ab)(c)()", &["ab", "c", ""][..]),
            // Inside a glyph's procedure, a mask's group and a form in one.
            ("(aq(b)Qc)", &["b", "ac"]),
            ("(a[(b)(c)]d)", &["b", "c", "ad"]),
            ("(a[(b[(c)]d)]e)", &["c", "bd", "ae"]),
            // One that its `Q` or its stream closes is let go of.
            ("q(aQ)", &[""]),
            ("(aq(bQc)", &["ac"]),
            ("(a[(b]c)", &["ac"]),
            ("(a[q(bq]c)", &["ac"]),
            ("(a[(b[(c]d)]e)", &["bd", "ae"]),
            // A save open where one ends closes no other.
            ("(aq)Q(b)", &["a", "b"]),
            ("q(aqb)Q(c)Q", &["ab", "c"]),
            // A second `BT` goes on with the one open, until the first `ET`.
            ("(a(b)c)", &["ab", "c"]),
            ("(a(b)[(c)]d)", &["ab", "c", "d"]),
            // What is outside waits for an `ET` of its own.
            ("a(b)c)", &["b", "ac"]),
            (")a)", &["", "a"]),
            // Restores and ends with nothing of theirs open.
            ("Q](a)", &["a"]),
            ("(a[Qb]c)", &["abc"]),
        ] {
            assert_eq!(taken(events), wanted, "{events}");
        }
    }

    /// One is open from its `BT` to its `ET`, or to what closes it, in every stream that
    /// runs meanwhile.
    #[test]
    fn whether_one_is_open_is_told() {
        let opens = |events: &str| {
            let mut objects: TextObjects<()> = TextObjects::default();
            let told = events.chars().map(|event| {
                match event {
                    '(' => objects.begin(),
                    ')' => {
                        objects.end();
                    }
                    'q' => objects.save(),
                    'Q' => objects.restore(),
                    '[' => objects.enter(),
                    _ => objects.leave(),
                }
                if objects.is_open() {
                    'x'
                } else {
                    '.'
                }
            });
            told.collect::<String>()
        };
        for (events, wanted) in [
            ("()q()", "x..x."),
            ("([()])", "xxxxx."),
            ("([(])", "xxxx."),
            ("[(](", ".x.x"),
            ("q(Q", ".x."),
        ] {
            assert_eq!(opens(events), wanted, "{events}");
        }
    }

    /// However many begin and never end, no more is kept than there are saves.
    #[test]
    fn what_is_kept_is_bounded_by_the_saves() {
        let each = "q(a[(".repeat(MAX_SAVES);
        assert_eq!(taken(&format!("{}b)", "(".repeat(10_000))), ["b"]);
        assert_eq!(taken(&format!("{each}b)")).len(), 1);
        let ends = "]Q".repeat(MAX_SAVES);
        assert_eq!(taken(&format!("(c{each}{ends})")), ["c"]);
    }
}
