//! Reed-Solomon check words over the fields the symbologies' words are in.
//!
//! Every two-dimensional symbology, and Australia Post's four-state code,
//! protects its words with a systematic Reed-Solomon code, and they differ in
//! three things: the field, where the generator polynomial's roots start, and
//! how a symbol's words are dealt into blocks. The first two are here, under
//! one name a field ([`Field`]); the third is each symbology's own.
//!
//! With α the field's primitive element and αᵇ its first root, the generator
//! polynomial of *n* check words is
//! g(x) = (x − αᵇ)(x − αᵇ⁺¹)…(x − αᵇ⁺ⁿ⁻¹). The data words are the
//! coefficients of a polynomial, the first word its highest power, and the
//! check words are those that make data and check words together a multiple of
//! g: the remainder of the data times xⁿ divided by g, each word negated.
//! Negation is the identity in a field of 2ᵐ elements, where subtraction is
//! addition, and 929 − *w* in GF(929).
//!
//! The multiplication tables are computed when a code is made rather than
//! carried, so a build that draws no barcode pays no bytes for them.

use std::fmt;

/// A finite field, with the generator polynomials' first root that the
/// symbologies using it start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    /// GF(16) on x⁴ + x + 1, roots from α: Aztec's mode message.
    Gf16,
    /// GF(64) on x⁶ + x + 1, roots from α: Aztec's six-bit words, MaxiCode,
    /// and Australia Post's customer barcode.
    Gf64,
    /// GF(256) on x⁸ + x⁴ + x³ + x² + 1, roots from 1: QR, Micro QR and rMQR.
    Gf256Qr,
    /// GF(256) on x⁸ + x⁵ + x³ + x² + 1, roots from α: Data Matrix and Aztec's
    /// eight-bit words.
    Gf256DataMatrix,
    /// GF(1024) on x¹⁰ + x³ + 1, roots from α: Aztec's ten-bit words.
    Gf1024,
    /// GF(4096) on x¹² + x⁶ + x⁵ + x³ + 1, roots from α: Aztec's twelve-bit
    /// words.
    Gf4096,
    /// GF(929), the integers modulo 929 with α = 3, roots from α: PDF417 and
    /// MicroPDF417.
    Gf929,
}

/// What a field's arithmetic is built on.
enum Structure {
    /// 2ᵐ elements: polynomials over GF(2) modulo this one, its leading term
    /// included, a word's bits their coefficients. α is x, the word 2.
    Binary(u32),
    /// The integers modulo a prime, with the root its other elements are the
    /// powers of.
    Prime { modulus: u32, root: u32 },
}

impl Field {
    /// Every field a symbology uses.
    pub const ALL: [Field; 7] = [
        Field::Gf16,
        Field::Gf64,
        Field::Gf256Qr,
        Field::Gf256DataMatrix,
        Field::Gf1024,
        Field::Gf4096,
        Field::Gf929,
    ];

    fn structure(self) -> Structure {
        match self {
            Field::Gf16 => Structure::Binary(0b1_0011),
            Field::Gf64 => Structure::Binary(0b100_0011),
            Field::Gf256Qr => Structure::Binary(0b1_0001_1101),
            Field::Gf256DataMatrix => Structure::Binary(0b1_0010_1101),
            Field::Gf1024 => Structure::Binary(0b100_0000_1001),
            Field::Gf4096 => Structure::Binary(0b1_0000_0110_1001),
            Field::Gf929 => Structure::Prime {
                modulus: 929,
                root: 3,
            },
        }
    }

    /// How many elements the field has. Its words are the numbers below this.
    pub fn order(self) -> usize {
        match self {
            Field::Gf16 => 16,
            Field::Gf64 => 64,
            Field::Gf256Qr | Field::Gf256DataMatrix => 256,
            Field::Gf1024 => 1024,
            Field::Gf4096 => 4096,
            Field::Gf929 => 929,
        }
    }

    /// The most words a code over the field has, data and check words
    /// together: one for each element that is not zero.
    pub fn longest_code(self) -> usize {
        self.order() - 1
    }

    /// The exponent of the first root of the field's generator polynomials:
    /// 0 where the roots start from 1, and 1 where they start from α.
    fn first_root(self) -> usize {
        match self {
            Field::Gf256Qr => 0,
            _ => 1,
        }
    }
}

/// Why words cannot be coded.
///
/// ```
/// use tinker_pdf_barcode::reed_solomon::{CodeError, Field, ReedSolomon};
///
/// // Four check words beside words of four bits each, of which a code has 15 at the most.
/// let code = ReedSolomon::new(Field::Gf16, 4)?;
/// assert_eq!(code.check_words(&[1, 2, 3]).map(|words| words.len()), Ok(4));
/// assert_eq!(code.check_words(&[16]), Err(CodeError::NotAnElement { word: 16, order: 16 }));
/// assert_eq!(code.check_words(&[0; 12]), Err(CodeError::TooLong { words: 16, most: 15 }));
/// # Ok::<(), CodeError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CodeError {
    /// The words asked for, data and check words together, are more than the
    /// field has nonzero elements.
    ///
    /// Remedy: shorten the data, or ask for fewer check words.
    TooLong { words: usize, most: usize },
    /// A data word is not an element of the field.
    ///
    /// Remedy: give words that are smaller than the field is large.
    NotAnElement { word: u16, order: usize },
}

impl fmt::Display for CodeError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodeError::TooLong { words, most } => {
                write!(
                    out,
                    "a code of {words} words, over a field that holds {most}"
                )
            }
            CodeError::NotAnElement { word, order } => {
                write!(
                    out,
                    "the word {word} is not one of the field's {order} elements"
                )
            }
        }
    }
}

impl std::error::Error for CodeError {}

/// A field's arithmetic, its multiplication through the powers of α.
struct Arithmetic {
    field: Field,
    /// αⁱ, for every exponent below the number of nonzero elements.
    powers: Vec<u16>,
    /// The exponent of each nonzero element. Zero's entry is never read.
    exponents: Vec<u16>,
}

impl Arithmetic {
    fn new(field: Field) -> Arithmetic {
        let cycle = field.longest_code();
        let mut powers = Vec::with_capacity(cycle);
        let mut exponents = vec![0; field.order()];
        let mut power: u32 = 1;
        for exponent in 0..cycle {
            // Below 4096, both of them.
            powers.push(power as u16);
            exponents[power as usize] = exponent as u16;
            power = match field.structure() {
                Structure::Binary(polynomial) => {
                    let shifted = power << 1;
                    if shifted as usize >= field.order() {
                        shifted ^ polynomial
                    } else {
                        shifted
                    }
                }
                Structure::Prime { modulus, root } => power * root % modulus,
            };
        }
        Arithmetic {
            field,
            powers,
            exponents,
        }
    }

    /// α to an exponent, whatever its size.
    fn power(&self, exponent: usize) -> u16 {
        self.powers[exponent % self.powers.len()]
    }

    fn multiply(&self, a: u16, b: u16) -> u16 {
        if a == 0 || b == 0 {
            return 0;
        }
        let sum = usize::from(self.exponents[usize::from(a)])
            + usize::from(self.exponents[usize::from(b)]);
        self.power(sum)
    }

    fn add(&self, a: u16, b: u16) -> u16 {
        match self.field.structure() {
            Structure::Binary(_) => a ^ b,
            Structure::Prime { modulus, .. } => ((u32::from(a) + u32::from(b)) % modulus) as u16,
        }
    }

    fn negate(&self, a: u16) -> u16 {
        match self.field.structure() {
            Structure::Binary(_) => a,
            Structure::Prime { modulus, .. } => ((modulus - u32::from(a)) % modulus) as u16,
        }
    }
}

/// A code of a fixed number of check words over one field.
pub struct ReedSolomon {
    arithmetic: Arithmetic,
    /// The generator polynomial, highest power first, its leading 1 included.
    generator: Vec<u16>,
}

impl ReedSolomon {
    /// The code of `check_words` check words over `field`.
    ///
    /// Refused where the check words leave no room for a data word.
    pub fn new(field: Field, check_words: usize) -> Result<ReedSolomon, CodeError> {
        let most = field.longest_code();
        if check_words >= most {
            return Err(CodeError::TooLong {
                words: check_words.saturating_add(1),
                most,
            });
        }
        let arithmetic = Arithmetic::new(field);
        let mut generator = Vec::with_capacity(check_words + 1);
        generator.push(1);
        for index in 0..check_words {
            // Times (x − αⁱ): each coefficient of the product is the one it
            // had, a power lower, less the root times the one above it.
            let root = arithmetic.negate(arithmetic.power(field.first_root() + index));
            generator.push(0);
            for place in (1..generator.len()).rev() {
                let above = arithmetic.multiply(generator[place - 1], root);
                generator[place] = arithmetic.add(generator[place], above);
            }
        }
        Ok(ReedSolomon {
            arithmetic,
            generator,
        })
    }

    /// The generator polynomial's coefficients, highest power first, the
    /// leading 1 included.
    pub fn generator(&self) -> &[u16] {
        &self.generator
    }

    /// The check words of `data`, in the order they follow it in.
    ///
    /// Refused where data and check words together are more than the field's
    /// longest code, and where a word is not one of its elements.
    pub fn check_words(&self, data: &[u16]) -> Result<Vec<u16>, CodeError> {
        let field = self.arithmetic.field;
        let count = self.generator.len() - 1;
        let words = data.len().saturating_add(count);
        if words > field.longest_code() {
            return Err(CodeError::TooLong {
                words,
                most: field.longest_code(),
            });
        }
        if let Some(&word) = data
            .iter()
            .find(|&&word| usize::from(word) >= field.order())
        {
            return Err(CodeError::NotAnElement {
                word,
                order: field.order(),
            });
        }
        // Long division, a data word at a time, `remainder` holding what is
        // left of the words so far times xⁿ.
        let mut remainder = vec![0; count];
        for &word in data {
            let Some(&first) = remainder.first() else {
                break;
            };
            let lead = self.arithmetic.negate(self.arithmetic.add(word, first));
            remainder.rotate_left(1);
            remainder[count - 1] = 0;
            for (slot, &coefficient) in remainder.iter_mut().zip(&self.generator[1..]) {
                let term = self.arithmetic.multiply(lead, coefficient);
                *slot = self.arithmetic.add(*slot, term);
            }
        }
        for word in &mut remainder {
            *word = self.arithmetic.negate(*word);
        }
        Ok(remainder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The code of `check_words` over `field`, which every test asks for
    /// within the field's length.
    fn code(field: Field, check_words: usize) -> ReedSolomon {
        ReedSolomon::new(field, check_words).expect("a code the field holds")
    }

    /// The value of a polynomial, highest power first, at α to `exponent`.
    fn value(arithmetic: &Arithmetic, polynomial: &[u16], exponent: usize) -> u16 {
        polynomial.iter().fold(0, |sum, &coefficient| {
            let scaled = arithmetic.multiply(sum, arithmetic.power(exponent));
            arithmetic.add(scaled, coefficient)
        })
    }

    /// α's powers are every nonzero element once, which is what makes the
    /// polynomial a field is built on primitive and 3 a primitive root of 929,
    /// and what every multiplication relies on.
    #[test]
    fn every_field_is_generated_by_its_primitive_element() {
        for field in Field::ALL {
            let arithmetic = Arithmetic::new(field);
            let mut elements = arithmetic.powers.clone();
            elements.sort_unstable();
            let nonzero: Vec<u16> = (1..field.order() as u16).collect();
            assert_eq!(elements, nonzero, "{field:?}");
        }
    }

    /// Generator polynomials as published, highest power first.
    #[test]
    fn published_generator_polynomials_are_computed() {
        // The Reed-Solomon code of ETSI EN 300 744, over the field QR uses
        // with the roots QR starts from, as BBC R&D's white paper WHP 031
        // (2.3.3) prints it.
        assert_eq!(
            code(Field::Gf256Qr, 16).generator(),
            [1, 59, 13, 104, 189, 68, 209, 30, 8, 163, 65, 41, 229, 98, 50, 36, 59]
        );
        // ITU-T J.83 Annex D, Figure D.5: the same field and the same first
        // root, in both of the forms the figure gives.
        let twenty = code(Field::Gf256Qr, 20);
        assert_eq!(
            twenty.generator(),
            [
                1, 152, 185, 240, 5, 111, 99, 6, 220, 112, 150, 69, 36, 187, 22, 228, 198, 121,
                121, 165, 174
            ]
        );
        let exponents = [
            0, 17, 60, 79, 50, 61, 163, 26, 187, 202, 180, 221, 225, 83, 239, 156, 164, 212, 212,
            188, 190,
        ];
        assert_eq!(
            twenty.generator(),
            exponents.map(|exponent| twenty.arithmetic.power(exponent))
        );
        // US patent 5,304,786, the PDF417 symbology's: (x + 926)(x + 920),
        // multiplied out modulo 929.
        assert_eq!(code(Field::Gf929, 2).generator(), [1, 917, 27]);
    }

    /// Check words as published, after the data they were published for.
    #[test]
    fn published_check_words_are_computed() {
        // Australia Post's *Customer Barcoding Technical Specifications*,
        // Diagram 10: the standard barcode of sorting code 39549554.
        assert_eq!(
            code(Field::Gf64, 4).check_words(&[4, 20, 49, 37, 49, 38, 23]),
            Ok(vec![54, 17, 53, 58])
        );
    }

    /// Published examples over a field a symbology uses whose roots start from
    /// 1 where that symbology's start from α. The field is what they prove,
    /// and the division.
    #[test]
    fn published_examples_from_another_first_root_are_computed() {
        // BBC R&D's WHP 031, 2.3.2 and 3.2: GF(16), four check words.
        let sixteen = with_roots_from_one(Field::Gf16, 4);
        assert_eq!(sixteen.generator(), [1, 15, 3, 1, 12]);
        let data: Vec<u16> = (1..=11).collect();
        assert_eq!(sixteen.check_words(&data), Ok(vec![3, 3, 12, 12]));
        // IEEE 802.3's RS(528, 514) code over GF(1024), its generator
        // polynomial and the example codeword of its Annex 91A: 514 words
        // counting down from 1023.
        let kilo = with_roots_from_one(Field::Gf1024, 14);
        assert_eq!(
            kilo.generator(),
            [1, 904, 6, 701, 32, 656, 925, 900, 614, 391, 592, 265, 945, 290, 432]
        );
        let data: Vec<u16> = (510..=1023).rev().collect();
        assert_eq!(
            kilo.check_words(&data),
            Ok(vec![
                451, 952, 674, 140, 539, 287, 460, 438, 559, 883, 542, 885, 930, 191
            ])
        );
    }

    /// A code whose generator's roots start from 1, whatever the field's own
    /// first root is.
    fn with_roots_from_one(field: Field, check_words: usize) -> ReedSolomon {
        let arithmetic = Arithmetic::new(field);
        let mut generator = vec![1];
        for exponent in 0..check_words {
            let root = arithmetic.negate(arithmetic.power(exponent));
            let mut product = generator.clone();
            product.push(0);
            for (place, &coefficient) in generator.iter().enumerate() {
                let term = arithmetic.multiply(coefficient, root);
                product[place + 1] = arithmetic.add(product[place + 1], term);
            }
            generator = product;
        }
        ReedSolomon {
            arithmetic,
            generator,
        }
    }

    /// Data and check words together are a multiple of the generator, so the
    /// polynomial they are the coefficients of is zero at every root of it:
    /// what a reader's correction starts from. At the roots alone, for the
    /// element before the first and the one after the last are not roots.
    #[test]
    fn a_codeword_is_a_multiple_of_its_generator() {
        for field in Field::ALL {
            let longest = field.longest_code();
            for check_words in [1, 2, 5, 7, longest / 2] {
                let code = code(field, check_words);
                let first = field.first_root();
                let roots = first..first + check_words;
                for root in roots.clone() {
                    assert_eq!(value(&code.arithmetic, code.generator(), root), 0);
                }
                assert_ne!(value(&code.arithmetic, code.generator(), roots.end), 0);
                // As many words as the field holds, and a few, whatever their
                // values are.
                for data_words in [1, 3, longest - check_words] {
                    let data: Vec<u16> = (0..data_words)
                        .map(|index| ((index * 7 + 3) % field.order()) as u16)
                        .collect();
                    let check = code.check_words(&data).expect("within the field");
                    assert_eq!(check.len(), check_words);
                    let word = [data, check].concat();
                    for root in roots.clone() {
                        assert_eq!(
                            value(&code.arithmetic, &word, root),
                            0,
                            "{field:?}, {data_words} data and {check_words} check words"
                        );
                    }
                }
            }
        }
    }

    /// A code longer than the field has nonzero elements would repeat a
    /// position, so it is refused, by the code and by the words handed to it;
    /// so is a word the field does not have.
    #[test]
    fn a_code_longer_than_its_field_is_refused() {
        for field in Field::ALL {
            let most = field.longest_code();
            assert_eq!(
                ReedSolomon::new(field, most).err(),
                Some(CodeError::TooLong {
                    words: most + 1,
                    most
                })
            );
            let code = code(field, 4);
            assert!(code.check_words(&vec![0; most - 4]).is_ok());
            assert_eq!(
                code.check_words(&vec![0; most - 3]),
                Err(CodeError::TooLong {
                    words: most + 1,
                    most
                })
            );
            let outside = field.order() as u16;
            assert_eq!(
                code.check_words(&[0, outside]),
                Err(CodeError::NotAnElement {
                    word: outside,
                    order: field.order()
                })
            );
        }
    }
}
