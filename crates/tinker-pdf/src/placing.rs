//! Where on a page something is put, and how large: worked out one way for all
//! that puts something on one.

/// How large something is on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    /// So many times as large as it is by itself: a text as its style has it,
    /// an image a point for a pixel (8.9.5.2), and a page or an SVG as its
    /// document shows it.
    Times(f64),
    /// As large as fits, turned as it is, in this part of the page's width and
    /// of its height.
    Within(f64),
    /// As small as covers the page. One that is turned by anything but a
    /// quarter of a turn covers it from the middle, wherever it is to stand.
    Cover,
}

impl Scale {
    /// Whether something can be as large.
    pub(crate) fn is_a_size(self) -> bool {
        match self {
            Scale::Times(factor) | Scale::Within(factor) => factor > 0.0 && factor.is_finite(),
            Scale::Cover => true,
        }
    }
}

/// Whether `at` is a part of a page's width and one of its height.
pub(crate) fn are_parts(at: [f64; 2]) -> bool {
    at.iter().all(|part| (0.0..=1.0).contains(part))
}

/// Where on a page something stands.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placing {
    pub(crate) scale: Scale,
    /// The cosine and the sine of how far it is turned about its middle,
    /// against the clock.
    pub(crate) turn: (f64, f64),
    /// Which parts of what it leaves of the page's width and height are left
    /// of it and under it.
    pub(crate) at: [f64; 2],
    /// How far it is moved from there, to the right and up.
    pub(crate) offset: [f64; 2],
}

impl Placing {
    /// What takes something `size` wide and high, its lower left corner at the
    /// origin, to where it stands on a page `page` wide and high.
    pub(crate) fn matrix(&self, size: [f64; 2], page: [f64; 2]) -> [f64; 6] {
        let (cos, sin) = self.turn;
        // How much of the page's width and height something turned has that is
        // so wide and so high by itself; and the other way about, what of its
        // own the page has.
        let span = |[width, height]: [f64; 2]| {
            [
                width * cos.abs() + height * sin.abs(),
                width * sin.abs() + height * cos.abs(),
            ]
        };
        let [wide, high] = span(size);
        let times = match self.scale {
            Scale::Times(factor) => factor,
            Scale::Within(part) => (part * page[0] / wide).min(part * page[1] / high),
            Scale::Cover => {
                let [across, up] = span(page);
                (across / size[0]).max(up / size[1])
            }
        };
        let square = cos == 0.0 || sin == 0.0;
        let at = match self.scale {
            Scale::Cover if !square => [0.5; 2],
            _ => self.at,
        };
        let middle = |axis: usize, extent: f64| {
            let low = at[axis] * (page[axis] - extent) + self.offset[axis];
            low + extent / 2.0
        };
        let middle = [middle(0, times * wide), middle(1, times * high)];
        about(middle, times, self.turn, size)
    }
}

/// What takes something `size` wide and high, its lower left corner at the
/// origin, to so many `times` its size with its middle at `middle`, turned as
/// [`Placing::turn`] says.
pub(crate) fn about(
    middle: [f64; 2],
    times: f64,
    (cos, sin): (f64, f64),
    size: [f64; 2],
) -> [f64; 6] {
    let [a, b, c, d] = [times * cos, times * sin, -times * sin, times * cos];
    let [half, tall] = size.map(|side| side / 2.0);
    [
        a,
        b,
        c,
        d,
        middle[0] - (a * half + c * tall),
        middle[1] - (b * half + d * tall),
    ]
}

/// The cosine and the sine of so many degrees: exact for quarters of a turn.
pub(crate) fn turn(degrees: f64) -> (f64, f64) {
    // What is less than nothing by next to nothing comes to a whole turn.
    let degrees = degrees.rem_euclid(360.0) % 360.0;
    let quarters = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)];
    let quarter = (0u8..).zip(quarters);
    let mut exact = quarter.filter(|(quarter, _)| f64::from(*quarter) * 90.0 == degrees);
    exact.next().map_or_else(
        || {
            let angle = tinker_pdf_math::to_radians(degrees);
            (tinker_pdf_math::cos(angle), tinker_pdf_math::sin(angle))
        },
        |(_, turn)| turn,
    )
}
