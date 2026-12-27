//! Mathematics read off a page (`docs/design/math-extraction.md`): formulas
//! this engine lays out from known MathML, read back with the structure that
//! states them hidden.
//!
//! What a page holds is known from the markup it was laid out from: the
//! characters of a formula are those its `/Formula` element encloses, and its
//! tree is the markup itself, compared in the canonical form. The page is asked
//! for both again by what it draws alone. Nothing here is compared with another
//! reader's answer (ruling 13).

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod mathml_support;
mod written_support;

use std::collections::BTreeSet;
use std::sync::Arc;

use mathml_support::face::{data_url, MathFace};
use tinker_pdf::math::{
    canonical, MathOptions, MathSource, MathWarning, MathZone, MAX_MATH_GLYPHS,
};
use tinker_pdf::{
    Document, DocumentBuilder, FontProvider, FontRequest, StructElement, StructKid, TextPage,
    TextPosition,
};
#[cfg(feature = "html")]
use tinker_pdf::{FromHtml as _, PageBox};

/// A formula the tests lay out and read: what stands in its `math` element, and
/// the LaTeX of that, written by hand, where it is displayed and where it
/// stands in a line.
struct Formula {
    mathml: &'static str,
    displayed: &'static str,
    inline: &'static str,
}

const fn formula(mathml: &'static str, latex: &'static str) -> Formula {
    moving(mathml, latex, latex)
}

/// A formula whose limits are scripts where it stands in a line.
const fn moving(mathml: &'static str, displayed: &'static str, inline: &'static str) -> Formula {
    Formula {
        mathml,
        displayed,
        inline,
    }
}

/// Scripts, of scripts, three deep, before their base and after it.
const SCRIPTS: [Formula; 17] = [
    formula(
        "<msup><mi>x</mi><mn>2</mn></msup>",
        r"x^{2}",
    ),
    formula(
        "<msub><mi>a</mi><mn>1</mn></msub><mo>+</mo><msub><mi>a</mi><mn>2</mn></msub><mo>+</mo>\
         <mi>⋯</mi><mo>+</mo><msub><mi>a</mi><mi>n</mi></msub>",
        r"a_{1} + a_{2} + \cdots + a_{n}",
    ),
    formula(
        "<msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup><mo>−</mo>\
         <msubsup><mi>y</mi><mrow><mi>j</mi><mi>k</mi></mrow>\
         <mrow><mi>n</mi><mo>+</mo><mn>1</mn></mrow></msubsup>",
        r"x_{i}^{2} - y_{jk}^{n + 1}",
    ),
    formula(
        "<msup><mi>e</mi><mrow><mo>−</mo><msup><mi>x</mi><mn>2</mn></msup></mrow></msup>",
        r"e^{-x^{2}}",
    ),
    formula(
        "<msup><mi>x</mi><msup><mi>y</mi><msup><mi>z</mi><mi>w</mi></msup></msup></msup>\
         <mo>=</mo><mn>1</mn>",
        r"x^{y^{z^{w}}} = 1",
    ),
    formula(
        "<msub><mi>x</mi><msub><mi>i</mi><msub><mi>j</mi><mi>k</mi></msub></msub></msub>\
         <mo>≤</mo><mi>y</mi>",
        r"x_{i_{j_{k}}} \leq y",
    ),
    formula(
        "<msup><mi>x</mi><msub><mi>n</mi><mi>k</mi></msub></msup><mo>+</mo>\
         <msub><mi>y</mi><msup><mi>m</mi><mn>2</mn></msup></msub>",
        r"x^{n_{k}} + y_{m^{2}}",
    ),
    formula(
        "<msubsup><mi>x</mi><msub><mi>i</mi><mi>j</mi></msub><msup><mi>k</mi><mi>l</mi></msup>\
         </msubsup><mo>∈</mo><msup><mi>ℝ</mi><mi>n</mi></msup>",
        r"x_{i_{j}}^{k^{l}} \in ℝ^{n}",
    ),
    formula(
        "<msup><mrow><mo>(</mo><mi>x</mi><mo>+</mo><mn>1</mn><mo>)</mo></mrow><mi>n</mi></msup>",
        r"(x + 1)^{n}",
    ),
    formula(
        "<msup><mi>f</mi><mo>′</mo></msup><mo>(</mo><mi>x</mi><mo>)</mo><mo>=</mo>\
         <mn>2</mn><mi>x</mi>",
        r"f^{\prime}(x) = 2x",
    ),
    formula(
        "<mmultiscripts><mi>C</mi><mi>k</mi><none/><mprescripts/><mi>n</mi><none/>\
         </mmultiscripts>",
        r"{}_{n}C_{k}",
    ),
    formula(
        "<mmultiscripts><mi>X</mi><mi>a</mi><mi>b</mi><mprescripts/><mi>c</mi><mi>d</mi>\
         </mmultiscripts><mo>→</mo><mi>Y</mi>",
        r"{}_{c}^{d}X_{a}^{b} \rightarrow Y",
    ),
    formula(
        "<mmultiscripts><mi>U</mi><mprescripts/><mn>92</mn><mn>238</mn></mmultiscripts>",
        r"{}_{92}^{238}U",
    ),
    formula(
        "<msup><mi>sin</mi><mn>2</mn></msup><mi>θ</mi><mo>+</mo>\
         <msup><mi>cos</mi><mn>2</mn></msup><mi>θ</mi><mo>=</mo><mn>1</mn>",
        r"\sin^{2} \theta + \cos^{2} \theta = 1",
    ),
    formula(
        "<msup><mi>x</mi><mn>2</mn></msup><msup><mi>y</mi><mn>3</mn></msup><mi>z</mi>",
        r"x^{2} y^{3} z",
    ),
    formula(
        "<msub><mi>log</mi><mn>2</mn></msub><mi>n</mi><mo>&lt;</mo><msub><mi>ℵ</mi><mn>0</mn></msub>",
        r"\log_{2} n < \aleph_{0}",
    ),
    formula(
        "<msup><mi>x</mi><mrow><mn>2</mn><mo>(</mo><mi>n</mi><mo>−</mo><mn>1</mn><mo>)</mo></mrow>\
         </msup><mo>⋅</mo><mn>3.14</mn>",
        r"x^{2(n - 1)} \cdot 3.14",
    ),
];

/// What else a row of tokens and scripts holds: indices in more than one pair,
/// delimiters side by side and in one another, letters of a style, words, and
/// the other ways to write a script.
const ROWS: [Formula; 26] = [
    formula(
        "<mmultiscripts><mi>T</mi><none/><mi>a</mi><mi>b</mi><none/></mmultiscripts><mo>≥</mo>\
         <mn>0</mn>",
        r"T^{a}{}_{b} \geq 0",
    ),
    formula(
        "<mmultiscripts><mi>R</mi><mi>a</mi><none/><none/><mi>b</mi><mi>c</mi><none/><mi>d</mi>\
         <none/></mmultiscripts><mo>≥</mo><mn>0</mn>",
        r"R_{a}{}^{b}{}_{cd} \geq 0",
    ),
    formula(
        "<msup><msub><mi>x</mi><mi>i</mi></msub><mn>2</mn></msup><mo>≤</mo><mn>1</mn>",
        r"x_{i}{}^{2} \leq 1",
    ),
    formula(
        "<msup><mrow><mo>|</mo><mi>x</mi><mo>|</mo></mrow><mn>2</mn></msup><mo>≤</mo><mn>1</mn>",
        r"|x|^{2} \leq 1",
    ),
    formula(
        "<mrow><mo>|</mo><mi>a</mi><mo>|</mo></mrow><mrow><mo>|</mo><mi>b</mi><mo>|</mo></mrow>\
         <mo>≥</mo><mi>c</mi>",
        r"|a||b| \geq c",
    ),
    formula(
        "<msup><mrow><mo>|</mo><msup><mi>x</mi><mrow><mo>|</mo><mi>a</mi><mo>|</mo></mrow></msup>\
         <mo>|</mo></mrow><mi>p</mi></msup><mo>≤</mo><mn>1</mn>",
        r"|x^{|a|}|^{p} \leq 1",
    ),
    formula(
        "<msubsup><mrow><mo>‖</mo><mi>x</mi><mo>‖</mo></mrow><mn>2</mn><mn>2</mn></msubsup>\
         <mo>∈</mo><mi>𝔽</mi>",
        r"\|x\|_{2}^{2} \in 𝔽",
    ),
    formula(
        "<msub><mi mathvariant=\"bold\">v</mi><mi mathvariant=\"normal\">e</mi></msub><mo>≥</mo>\
         <mi mathvariant=\"bold-italic\">w</mi>",
        r"\mathbf{v}_{\mathrm{e}} \geq 𝒘",
    ),
    formula(
        "<msup><mi>A</mi><mi mathvariant=\"normal\">T</mi></msup><mo>≠</mo>\
         <msup><mi>A</mi><mrow><mo>−</mo><mn>1</mn></mrow></msup>",
        r"A^{\mathrm{T}} \neq A^{-1}",
    ),
    formula(
        "<msup><mi>f</mi><mrow><mo>(</mo><mi>n</mi><mo>)</mo></mrow></msup><mo>(</mo><mi>x</mi>\
         <mo>)</mo><mo>≡</mo><mn>0</mn>",
        r"f^{(n)}(x) \equiv 0",
    ),
    formula(
        "<mmultiscripts><mi>F</mi><mn>1</mn><none/><mprescripts/><mn>2</mn><none/></mmultiscripts>\
         <mo>(</mo><mi>a</mi><mo>,</mo><mi>b</mi><mo>;</mo><mi>c</mi><mo>;</mo><mi>ζ</mi><mo>)</mo>\
         <mo>≥</mo><mn>0</mn>",
        r"{}_{2}F_{1}(a, b; c; \zeta) \geq 0",
    ),
    formula(
        "<mi>f</mi><mo>:</mo><mi>X</mi><mo>→</mo><msub><mi>Y</mi><mn>0</mn></msub>",
        r"f : X \rightarrow Y_{0}",
    ),
    formula(
        "<mo>{</mo><mi>x</mi><mo>|</mo><mrow><mo>|</mo><mi>x</mi><mo>|</mo></mrow><mo>&gt;</mo>\
         <mn>0</mn><mo>}</mo><mo>≠</mo><mi>∅</mi>",
        r"\{x \mid |x| > 0\} \neq \emptyset",
    ),
    formula(
        "<msup><mi>x</mi><mo>*</mo></msup><mo>⊗</mo><msup><mi>y</mi><mo>†</mo></msup>",
        r"x^{*} \otimes y^{\dagger}",
    ),
    formula(
        "<msub><mi>x</mi><mi>max</mi></msub><mo>≤</mo><msub><mi>E</mi><mtext>kin</mtext></msub>",
        r"x_{\max} \leq E_{\textrm{kin}}",
    ),
    formula(
        "<mi>n</mi><mo>!</mo><mo>≤</mo><msup><mi>n</mi><mi>n</mi></msup>",
        r"n! \leq n^{n}",
    ),
    formula(
        "<msubsup><mi>a</mi><mrow><mi>n</mi><mo>+</mo><mn>1</mn></mrow><mrow><mn>2</mn><mi>k</mi>\
         </mrow></msubsup><msub><mi>b</mi><mrow><mi>i</mi><mo>,</mo><mi>j</mi></mrow></msub>\
         <mo>≤</mo><mn>1</mn>",
        r"a_{n + 1}^{2k} b_{i, j} \leq 1",
    ),
    formula(
        "<msup><mo>∂</mo><mn>2</mn></msup><mi>u</mi><mo>+</mo><mo>∇</mo><mi>v</mi><mo>=</mo>\
         <mn>0</mn>",
        r"\partial^{2} u + \nabla v = 0",
    ),
    formula(
        "<msup><mi>x</mi><mrow><mo>′</mo><mo>′</mo></mrow></msup><mo>+</mo>\
         <msup><mi>x</mi><mo>″</mo></msup><mo>≥</mo><mn>0</mn>",
        r"x^{\prime\prime} + x^{\prime\prime} \geq 0",
    ),
    formula(
        "<mo>−</mo><mn>5</mn><mo>&lt;</mo><mi>x</mi><mo>≤</mo><mn>1,234.5</mn>",
        r"-5 < x \leq 1{,}234.5",
    ),
    formula(
        "<mi>x</mi><mo>∈</mo><mo>[</mo><mn>0</mn><mo>,</mo><mn>1</mn><mo>)</mo><mo>∪</mo>\
         <mo>{</mo><mn>2</mn><mo>}</mo>",
        r"x \in [0, 1) \cup \{2\}",
    ),
    formula(
        "<msup><mrow><mo>(</mo><msup><mi>x</mi><mn>2</mn></msup><mo>+</mo>\
         <msup><mi>y</mi><mn>2</mn></msup><mo>)</mo></mrow><mn>2</mn></msup><mo>≥</mo><mn>0</mn>",
        r"(x^{2} + y^{2})^{2} \geq 0",
    ),
    formula(
        "<mo>¬</mo><mi>p</mi><mo>∧</mo><mi>q</mi><mo>⇒</mo><mo>∃</mo><mi>x</mi><mo>∀</mo><mi>y</mi>",
        r"\neg p \wedge q \Rightarrow \exists x \forall y",
    ),
    formula(
        "<msup><mi>a</mi><mo>+</mo></msup><mo>−</mo><msup><mi>a</mi><mo>−</mo></msup><mo>≥</mo>\
         <msup><mi>Δ</mi><mn>2</mn></msup><mi>Γ</mi><mi>φ</mi>",
        r"a^{+} - a^{-} \geq \Delta^{2} \Gamma \varphi",
    ),
    formula(
        "<mrow><mo stretchy=\"false\">|</mo><mi>A</mi><mo stretchy=\"false\">|</mo></mrow>\
         <mo>≥</mo><msub><mi>ℵ</mi><mn>1</mn></msub>",
        r"|A| \geq \aleph_{1}",
    ),
    formula(
        "<msup><mi>x</mi><mrow><mo>−</mo><mfenced><mi>a</mi><mi>b</mi></mfenced></mrow></msup>\
         <mo>≥</mo><mn>0</mn>",
        r"x^{-(a, b)} \geq 0",
    ),
];

/// Fractions, radicals and large operators, in one another.
const STACKED: [Formula; 22] = [
    formula(
        "<mi>x</mi><mo>=</mo><mfrac><mrow><mo>−</mo><mi>b</mi><mo>±</mo><msqrt>\
         <msup><mi>b</mi><mn>2</mn></msup><mo>−</mo><mn>4</mn><mi>a</mi><mi>c</mi></msqrt></mrow>\
         <mrow><mn>2</mn><mi>a</mi></mrow></mfrac>",
        r"x = \frac{-b \pm \sqrt{b^{2} - 4ac}}{2a}",
    ),
    moving(
        "<munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>\
         <mi>i</mi><mo>=</mo><mfrac><mrow><mi>n</mi><mo>(</mo><mi>n</mi><mo>+</mo><mn>1</mn>\
         <mo>)</mo></mrow><mn>2</mn></mfrac>",
        r"\sum\limits_{i = 1}^{n} i = \frac{n(n + 1)}{2}",
        r"\sum_{i = 1}^{n} i = \frac{n(n + 1)}{2}",
    ),
    formula(
        "<msubsup><mo>∫</mo><mn>0</mn><mi>∞</mi></msubsup>\
         <msup><mi>e</mi><mrow><mo>−</mo><msup><mi>x</mi><mn>2</mn></msup></mrow></msup>\
         <mi>d</mi><mi>x</mi><mo>=</mo><mfrac><msqrt><mi>π</mi></msqrt><mn>2</mn></mfrac>",
        r"\int_{0}^{\infty} e^{-x^{2}} dx = \frac{\sqrt{\pi}}{2}",
    ),
    formula(
        "<mfrac><mn>1</mn><mrow><mi>σ</mi><msqrt><mn>2</mn><mi>π</mi></msqrt></mrow></mfrac>\
         <msup><mi>e</mi><mrow><mo>−</mo><mfrac><mn>1</mn><mn>2</mn></mfrac>\
         <msup><mi>z</mi><mn>2</mn></msup></mrow></msup>",
        r"\frac{1}{\sigma \sqrt{2 \pi}} e^{-\frac{1}{2} z^{2}}",
    ),
    formula(
        "<mroot><mi>x</mi><mn>3</mn></mroot><mo>+</mo><msqrt><mfrac><mi>a</mi><mi>b</mi></mfrac>\
         </msqrt><mo>≤</mo><mn>3</mn>",
        r"\sqrt[3]{x} + \sqrt{\frac{a}{b}} \leq 3",
    ),
    formula(
        "<mfrac><mn>1</mn><mrow><mn>1</mn><mo>+</mo><mfrac><mn>1</mn><mrow><mn>1</mn><mo>+</mo>\
         <mfrac><mn>1</mn><mi>x</mi></mfrac></mrow></mfrac></mrow></mfrac>",
        r"\frac{1}{1 + \frac{1}{1 + \frac{1}{x}}}",
    ),
    formula(
        "<msqrt><mi>x</mi><mo>+</mo><msqrt><mi>y</mi><mo>+</mo><msqrt><mi>z</mi></msqrt></msqrt>\
         </msqrt>",
        r"\sqrt{x + \sqrt{y + \sqrt{z}}}",
    ),
    moving(
        "<munderover><mo>∏</mo><mrow><mi>k</mi><mo>=</mo><mn>1</mn></mrow><mi>∞</mi></munderover>\
         <mfrac><mrow><mn>1</mn><mo>−</mo><msup><mi>q</mi><mrow><mn>2</mn><mi>k</mi></mrow></msup>\
         </mrow><mrow><mn>1</mn><mo>−</mo><msup><mi>q</mi><mi>k</mi></msup></mrow></mfrac>",
        r"\prod\limits_{k = 1}^{\infty} \frac{1 - q^{2k}}{1 - q^{k}}",
        r"\prod_{k = 1}^{\infty} \frac{1 - q^{2k}}{1 - q^{k}}",
    ),
    moving(
        "<mover accent=\"true\"><mi>x</mi><mo>¯</mo></mover><mo>=</mo>\
         <mfrac><mn>1</mn><mi>n</mi></mfrac>\
         <munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>\
         <msub><mi>x</mi><mi>i</mi></msub>",
        r"\bar{x} = \frac{1}{n} \sum\limits_{i = 1}^{n} x_{i}",
        r"\bar{x} = \frac{1}{n} \sum_{i = 1}^{n} x_{i}",
    ),
    formula(
        "<mfrac><mrow><mo>∂</mo><mi>u</mi></mrow><mrow><mo>∂</mo><mi>t</mi></mrow></mfrac><mo>=</mo>\
         <mi>k</mi><mfrac><mrow><msup><mo>∂</mo><mn>2</mn></msup><mi>u</mi></mrow>\
         <mrow><mo>∂</mo><msup><mi>x</mi><mn>2</mn></msup></mrow></mfrac>",
        r"\frac{\partial u}{\partial t} = k \frac{\partial^{2} u}{\partial x^{2}}",
    ),
    formula(
        "<mo>∮</mo><mi>E</mi><mo>⋅</mo><mi>d</mi><mi>A</mi><mo>=</mo>\
         <mfrac><mi>Q</mi><msub><mi>ε</mi><mn>0</mn></msub></mfrac>",
        r"\oint E \cdot dA = \frac{Q}{\varepsilon_{0}}",
    ),
    moving(
        "<munder><mo>∑</mo><mrow><mn>1</mn><mo>≤</mo><mi>i</mi><mo>&lt;</mo><mi>j</mi><mo>≤</mo>\
         <mi>n</mi></mrow></munder><msub><mi>x</mi><mrow><mi>i</mi><mi>j</mi></mrow></msub>",
        r"\sum\limits_{1 \leq i < j \leq n} x_{ij}",
        r"\sum_{1 \leq i < j \leq n} x_{ij}",
    ),
    formula(
        "<mover><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow><mo>⏞</mo></mover><mo>=</mo>\
         <munder><mrow><mi>c</mi><mo>+</mo><mi>d</mi></mrow><mo>⏟</mo></munder>",
        r"\overbrace{a + b} = \underbrace{c + d}",
    ),
    formula(
        "<mover accent=\"true\"><mi>v</mi><mo>→</mo></mover><mo>⋅</mo>\
         <mover accent=\"true\"><mi>w</mi><mo>^</mo></mover>",
        r"\vec{v} \cdot \hat{w}",
    ),
    formula(
        "<msup><mi>x</mi><mfrac><mn>1</mn><mn>2</mn></mfrac></msup><mo>≠</mo>\
         <msup><mi>x</mi><mrow><mi>n</mi><mo>/</mo><mn>2</mn></mrow></msup>",
        r"x^{\frac{1}{2}} \neq x^{n/2}",
    ),
    formula(
        "<mfrac><mfrac><mi>a</mi><mi>b</mi></mfrac><mfrac><mi>c</mi><mi>d</mi></mfrac></mfrac>\
         <mo>=</mo><mfrac><mrow><mi>a</mi><mi>d</mi></mrow><mrow><mi>b</mi><mi>c</mi></mrow></mfrac>",
        r"\frac{\frac{a}{b}}{\frac{c}{d}} = \frac{ad}{bc}",
    ),
    moving(
        "<munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>m</mi></munderover>\
         <munderover><mo>∑</mo><mrow><mi>j</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>\
         <msub><mi>a</mi><mrow><mi>i</mi><mi>j</mi></mrow></msub>",
        r"\sum\limits_{i = 1}^{m} \sum\limits_{j = 1}^{n} a_{ij}",
        r"\sum_{i = 1}^{m} \sum_{j = 1}^{n} a_{ij}",
    ),
    formula(
        "<mi>X</mi><mover><mo>→</mo><mi>f</mi></mover><mi>Y</mi>",
        r"X \stackrel{f}{\rightarrow} Y",
    ),
    formula(
        "<munder><mi>max</mi><mrow><mi>x</mi><mo>∈</mo><mi>A</mi></mrow></munder>\
         <mi>f</mi><mo>(</mo><mi>x</mi><mo>)</mo>",
        r"\max\limits_{x \in A} f(x)",
    ),
    formula(
        "<mfrac><mrow><mi>d</mi><mi>y</mi></mrow><mrow><mi>d</mi><mi>x</mi></mrow></mfrac>\
         <mo>=</mo><mi>lim</mi><mfrac><mrow><mi>Δ</mi><mi>y</mi></mrow>\
         <mrow><mi>Δ</mi><mi>x</mi></mrow></mfrac>",
        r"\frac{dy}{dx} = \lim \frac{\Delta y}{\Delta x}",
    ),
    formula(
        "<mfrac><mrow><msubsup><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi>\
         </msubsup><msub><mi>x</mi><mi>i</mi></msub></mrow><mi>n</mi></mfrac>",
        r"\frac{\sum_{i = 1}^{n} x_{i}}{n}",
    ),
    formula(
        "<munder><mi>lim</mi><mrow><mi>n</mi><mo>→</mo><mi>∞</mi></mrow></munder>\
         <msqrt><mfrac><mrow><mi>n</mi><mo>+</mo><mn>1</mn></mrow><mi>n</mi></mfrac></msqrt>\
         <mo>=</mo><mn>1</mn>",
        r"\lim\limits_{n \rightarrow \infty} \sqrt{\frac{n + 1}{n}} = 1",
    ),
];

/// Matrices, cases, and what stands between tall delimiters.
const GRIDS: [Formula; 18] = [
    formula(
        "<mi>A</mi><mo>=</mo><mrow><mo>(</mo><mtable><mtr><mtd><mi>a</mi></mtd>\
         <mtd><mi>b</mi></mtd></mtr><mtr><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable>\
         <mo>)</mo></mrow>",
        r"A = \left( \begin{array}{cc} a & b \\ c & d \end{array} \right)",
    ),
    formula(
        "<mi>det</mi><mrow><mo>|</mo><mtable><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr>\
         <mtr><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable><mo>|</mo></mrow><mo>=</mo>\
         <mi>a</mi><mi>d</mi><mo>−</mo><mi>b</mi><mi>c</mi>",
        r"\det \left| \begin{array}{cc} a & b \\ c & d \end{array} \right| = ad - bc",
    ),
    formula(
        "<mrow><mo>|</mo><mi>x</mi><mo>|</mo></mrow><mo>=</mo><mrow><mo>{</mo><mtable>\
         <mtr><mtd><mi>x</mi></mtd><mtd><mi>x</mi><mo>≥</mo><mn>0</mn></mtd></mtr>\
         <mtr><mtd><mo>−</mo><mi>x</mi></mtd><mtd><mi>x</mi><mo>&lt;</mo><mn>0</mn></mtd></mtr>\
         </mtable></mrow>",
        r"|x| = \left\{ \begin{array}{cc} x & x \geq 0 \\ -x & x < 0 \end{array} \right.",
    ),
    formula(
        "<mrow><mo>[</mo><mtable><mtr><mtd><mn>1</mn></mtd><mtd><mn>0</mn></mtd>\
         <mtd><mn>0</mn></mtd></mtr><mtr><mtd><mn>0</mn></mtd><mtd><mn>1</mn></mtd>\
         <mtd><mn>0</mn></mtd></mtr><mtr><mtd><mn>0</mn></mtd><mtd><mn>0</mn></mtd>\
         <mtd><mn>1</mn></mtd></mtr></mtable><mo>]</mo></mrow><mi>v</mi><mo>=</mo><mi>v</mi>",
        r"\left[ \begin{array}{ccc} 1 & 0 & 0 \\ 0 & 1 & 0 \\ 0 & 0 & 1 \end{array} \right] v = v",
    ),
    formula(
        "<mi>v</mi><mo>=</mo><mrow><mo>(</mo><mtable><mtr><mtd><mi>x</mi></mtd></mtr>\
         <mtr><mtd><mi>y</mi></mtd></mtr><mtr><mtd><mi>z</mi></mtd></mtr></mtable><mo>)</mo></mrow>",
        r"v = \left( \begin{array}{c} x \\ y \\ z \end{array} \right)",
    ),
    formula(
        "<msup><mrow><mo>(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac><mo>)</mo></mrow><mn>2</mn></msup>\
         <mo>=</mo><mfrac><msup><mi>a</mi><mn>2</mn></msup><msup><mi>b</mi><mn>2</mn></msup></mfrac>",
        r"\left( \frac{a}{b} \right)^{2} = \frac{a^{2}}{b^{2}}",
    ),
    formula(
        "<mrow><mo>⌊</mo><mfrac><mi>n</mi><mn>2</mn></mfrac><mo>⌋</mo></mrow><mo>+</mo>\
         <mrow><mo>⌈</mo><mfrac><mi>n</mi><mn>2</mn></mfrac><mo>⌉</mo></mrow><mo>=</mo><mi>n</mi>",
        r"\left\lfloor \frac{n}{2} \right\rfloor + \left\lceil \frac{n}{2} \right\rceil = n",
    ),
    formula(
        "<mrow><mo>(</mo><mfrac linethickness=\"0\"><mi>n</mi><mi>k</mi></mfrac><mo>)</mo></mrow>\
         <mo>=</mo><mfrac><mrow><mi>n</mi><mo>!</mo></mrow><mrow><mi>k</mi><mo>!</mo><mo>(</mo>\
         <mi>n</mi><mo>−</mo><mi>k</mi><mo>)</mo><mo>!</mo></mrow></mfrac>",
        r"\left( {n \atop k} \right) = \frac{n!}{k!(n - k)!}",
    ),
    formula(
        "<mrow><mo>[</mo><mtable><mtr><mtd><mrow><mo>(</mo><mtable><mtr><mtd><mi>a</mi></mtd>\
         <mtd><mi>b</mi></mtd></mtr><mtr><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable>\
         <mo>)</mo></mrow></mtd><mtd><mi>u</mi></mtd></mtr><mtr><mtd><mi>w</mi></mtd>\
         <mtd><mn>1</mn></mtd></mtr></mtable><mo>]</mo></mrow>",
        r"\left[ \begin{array}{cc} \left( \begin{array}{cc} a & b \\ c & d \end{array} \right) & u \\ w & 1 \end{array} \right]",
    ),
    formula(
        "<mrow><mo>(</mo><mtable><mtr><mtd><mfrac><mn>1</mn><mn>2</mn></mfrac></mtd>\
         <mtd><msup><mi>x</mi><mn>2</mn></msup></mtd></mtr><mtr><mtd><msqrt><mi>y</mi></msqrt></mtd>\
         <mtd><msub><mi>z</mi><mi>i</mi></msub></mtd></mtr></mtable><mo>)</mo></mrow>",
        r"\left( \begin{array}{cc} \frac{1}{2} & x^{2} \\ \sqrt{y} & z_{i} \end{array} \right)",
    ),
    formula(
        "<mrow><mo>[</mo><mtable><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr>\
         <mtr><mtd></mtd><mtd><mi>c</mi></mtd></mtr></mtable><mo>]</mo></mrow>",
        r"\left[ \begin{array}{cc} a & b \\ & c \end{array} \right]",
    ),
    formula(
        "<munder><mi>lim</mi><mrow><mi>n</mi><mo>→</mo><mi>∞</mi></mrow></munder>\
         <msup><mrow><mo>(</mo><mn>1</mn><mo>+</mo><mfrac><mn>1</mn><mi>n</mi></mfrac><mo>)</mo>\
         </mrow><mi>n</mi></msup><mo>=</mo><mi>e</mi>",
        r"\lim\limits_{n \rightarrow \infty} \left( 1 + \frac{1}{n} \right)^{n} = e",
    ),
    formula(
        "<msup><mi>e</mi><mrow><mo>−</mo><msup><mrow><mo>(</mo><mfrac><mrow><mi>x</mi><mo>−</mo>\
         <mi>μ</mi></mrow><mi>σ</mi></mfrac><mo>)</mo></mrow><mn>2</mn></msup></mrow></msup>",
        r"e^{-\left( \frac{x - \mu}{\sigma} \right)^{2}}",
    ),
    formula(
        "<mrow><mo>‖</mo><mi>x</mi><mo>‖</mo></mrow><mo>=</mo>\
         <msqrt><mrow><mo>⟨</mo><mi>x</mi><mo>,</mo><mi>x</mi><mo>⟩</mo></mrow></msqrt>",
        r"\|x\| = \sqrt{\langle x, x \rangle}",
    ),
    formula(
        "<mi>P</mi><mrow><mo>(</mo><mi>A</mi><mo>|</mo><mi>B</mi><mo>)</mo></mrow><mo>=</mo>\
         <mfrac><mrow><mi>P</mi><mo>(</mo><mi>B</mi><mo>|</mo><mi>A</mi><mo>)</mo><mi>P</mi>\
         <mo>(</mo><mi>A</mi><mo>)</mo></mrow><mrow><mi>P</mi><mo>(</mo><mi>B</mi><mo>)</mo></mrow>\
         </mfrac>",
        r"P(A \mid B) = \frac{P(B \mid A)P(A)}{P(B)}",
    ),
    formula(
        "<msub><mi>a</mi><mi>n</mi></msub><mo>=</mo><mrow><mo>{</mo><mtable>\
         <mtr><mtd><mn>1</mn></mtd><mtd><mtext>if odd</mtext></mtd></mtr>\
         <mtr><mtd><mi>n</mi></mtd><mtd><mtext>if even</mtext></mtd></mtr></mtable></mrow>",
        r"a_{n} = \left\{ \begin{array}{cc} 1 & \textrm{if odd} \\ n & \textrm{if even} \end{array} \right.",
    ),
    formula(
        "<mrow><mo>(</mo><mtable><mtr><mtd><msub><mi>a</mi><mn>11</mn></msub></mtd>\
         <mtd><mi>⋯</mi></mtd><mtd><msub><mi>a</mi><mrow><mn>1</mn><mi>n</mi></mrow></msub></mtd>\
         </mtr><mtr><mtd><mi>⋮</mi></mtd><mtd><mi>⋱</mi></mtd><mtd><mi>⋮</mi></mtd></mtr>\
         <mtr><mtd><msub><mi>a</mi><mrow><mi>m</mi><mn>1</mn></mrow></msub></mtd>\
         <mtd><mi>⋯</mi></mtd><mtd><msub><mi>a</mi><mrow><mi>m</mi><mi>n</mi></mrow></msub></mtd>\
         </mtr></mtable><mo>)</mo></mrow>",
        r"\left( \begin{array}{ccc} a_{11} & \cdots & a_{1n} \\ \vdots & \ddots & \vdots \\ a_{m1} & \cdots & a_{mn} \end{array} \right)",
    ),
    formula(
        "<mo>{</mo><mi>x</mi><mo>∈</mo><mi>A</mi><mo>|</mo><mi>x</mi><mo>≥</mo><mn>0</mn><mo>}</mo>",
        r"\{x \in A \mid x \geq 0\}",
    ),
];

/// Every formula of the file.
fn formulas() -> impl Iterator<Item = &'static Formula> {
    SCRIPTS.iter().chain(&ROWS).chain(&STACKED).chain(&GRIDS)
}

/// Every way three scripts nest, each in the next, twice: a subscript, a
/// superscript, either with the other beside it, a subscript before the base
/// with one after it, and a superscript before it. What stands round them is
/// taken in turn from what formulas hold there.
fn nested_scripts() -> Vec<String> {
    const BASES: [&str; 11] = [
        "<mi>x</mi>",
        "<mi>W</mi>",
        "<mi>f</mi>",
        "<mi>γ</mi>",
        "<mn>2</mn>",
        "<mi>j</mi>",
        "<mrow><mo>(</mo><mi>a</mi><mo>+</mo><mn>1</mn><mo>)</mo></mrow>",
        "<mi>Ω</mi>",
        "<mi mathvariant=\"bold\">u</mi>",
        "<mi>max</mi>",
        "<mrow><mo>|</mo><mi>q</mi><mo>|</mo></mrow>",
    ];
    const ENDS: [&str; 7] = [
        "<mi>n</mi>",
        "<mn>12</mn>",
        "<mrow><mi>k</mi><mo>+</mo><mn>1</mn></mrow>",
        "<mrow><mo>−</mo><mn>1</mn></mrow>",
        "<mrow><mi>i</mi><mi>j</mi></mrow>",
        "<mo>*</mo>",
        "<mrow><mo>(</mo><mi>p</mi><mo>)</mo></mrow>",
    ];
    const WAYS: usize = 6;
    let (mut bases, mut ends) = (0, 0);
    let mut base = || {
        bases += 1;
        BASES[5 * bases % BASES.len()]
    };
    let mut end = || {
        ends += 1;
        ENDS[3 * ends % ENDS.len()]
    };
    let mut nests = Vec::new();
    let shapes = WAYS.pow(3);
    for at in 0..2 * shapes {
        let mut inner = end().to_owned();
        for level in [WAYS * WAYS, WAYS, 1] {
            let base = base();
            inner = match at / level % WAYS {
                0 => format!("<msub>{base}{inner}</msub>"),
                1 => format!("<msup>{base}{inner}</msup>"),
                2 => format!("<msubsup>{base}{inner}{}</msubsup>", end()),
                3 => format!("<msubsup>{base}{}{inner}</msubsup>", end()),
                4 => format!(
                    "<mmultiscripts>{base}{}<none/><mprescripts/>{inner}<none/></mmultiscripts>",
                    end()
                ),
                _ => format!("<mmultiscripts>{base}<mprescripts/><none/>{inner}</mmultiscripts>"),
            };
        }
        let display = if at < shapes {
            " display=\"block\""
        } else {
            ""
        };
        nests.push(format!("<math{display}>{inner}<mo>≤</mo><mi>y</mi></math>"));
    }
    nests
}

/// The ways a formula is stacked: in a fraction, either part; under a radical's
/// bar and as its index; under a large operator's limits, a name's, and as one of
/// them; under an arrow, a line and a brace, and over a brace with its label;
/// between delimiters with a power; and as a script.
const STACKS: [&str; 17] = [
    "<mfrac>@#</mfrac>",
    "<mfrac>#@</mfrac>",
    "<msqrt>@</msqrt>",
    "<mroot>@<mn>3</mn></mroot>",
    "<mroot>#@</mroot>",
    "<mrow><munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi>\
     </munderover>@</mrow>",
    "<mrow><munder><mo>∑</mo>@</munder>#</mrow>",
    "<mrow><munderover><mo>∏</mo><mi>k</mi>@</munderover>#</mrow>",
    "<mrow><munder><mi>lim</mi><mrow><mi>z</mi><mo>→</mo><mn>0</mn></mrow></munder>@</mrow>",
    "<mrow><msubsup><mo>∫</mo><mn>0</mn>@</msubsup>#</mrow>",
    "<mover accent=\"true\">@<mo>→</mo></mover>",
    "<mover accent=\"true\">@<mo>¯</mo></mover>",
    "<mover>@<mo>⏞</mo></mover>",
    "<munder><munder>@<mo>⏟</mo></munder><mi>n</mi></munder>",
    "<msup><mrow><mo>(</mo>@<mo>)</mo></mrow><mn>2</mn></msup>",
    "<msup><mi>u</mi>@</msup>",
    "<msub><mi>v</mi>@</msub>",
];

/// What stands round the stacks, as formulas hold there.
const LEAVES: [&str; 7] = [
    "<mi>x</mi>",
    "<mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow>",
    "<mn>12</mn>",
    "<msup><mi>t</mi><mn>2</mn></msup>",
    "<mrow><mn>2</mn><mi>k</mi></mrow>",
    "<mi>W</mi>",
    "<msub><mi>y</mi><mi>j</mi></msub>",
];

/// Takes from `texts` in turn, `step` further on each time.
fn turns(texts: &'static [&'static str], step: usize) -> impl FnMut() -> &'static str {
    let mut taken = 0;
    move || {
        taken += 1;
        texts[step * taken % texts.len()]
    }
}

/// Each of `formulas`, what stands in a `math` element, displayed and in a
/// sentence.
fn both_ways(formulas: Vec<String>) -> Vec<String> {
    let both = formulas.into_iter().flat_map(|formula| {
        [" display=\"block\"", ""].map(|display| format!("<math{display}>{formula}</math>"))
    });
    both.collect()
}

/// Every `stride`th way so many [`STACKS`] nest, each in the next, displayed and
/// in a sentence, with [`LEAVES`] in turn round them.
fn nested_stacks(levels: u32, stride: usize) -> Vec<String> {
    let mut leaf = turns(&LEAVES, 3);
    let mut nests = Vec::new();
    for at in (0..STACKS.len().pow(levels)).step_by(stride) {
        let mut inner = leaf().to_owned();
        for level in (0..levels).rev() {
            let stack = STACKS[at / STACKS.len().pow(level) % STACKS.len()];
            // The leaf beside it is drawn from the others only where there is one.
            let beside = if stack.contains('#') { leaf() } else { "" };
            inner = stack.replace('#', beside).replace('@', &inner);
        }
        nests.push(format!("{inner}<mo>≤</mo><mi>y</mi>"));
    }
    both_ways(nests)
}

/// `inside` between the two delimiters `fences`, or after the only one.
fn fenced(fences: &str, inside: &str) -> String {
    let mut fences = fences.chars().map(|c| format!("<mo>{c}</mo>"));
    let [open, close] = [fences.next(), fences.next()].map(Option::unwrap_or_default);
    format!("<mrow>{open}{inside}{close}</mrow>")
}

/// So many `rows` of so many `columns` of what `cell` gives.
fn table(rows: usize, columns: usize, cell: &mut impl FnMut() -> &'static str) -> String {
    let mut row = || {
        let cells = (0..columns).map(|_| format!("<mtd>{}</mtd>", cell()));
        format!("<mtr>{}</mtr>", cells.collect::<String>())
    };
    let rows = (0..rows).map(|_| row());
    format!("<mtable>{}</mtable>", rows.collect::<String>())
}

/// Matrices of every size to four by four between every pair of delimiters, one
/// displayed and the next in a sentence; and both ways the cases of a value, and
/// matrices and rows over one another with no bar between them in each of the
/// [`STACKS`] and in one another, and the stacks in them.
fn grids() -> Vec<String> {
    const FENCES: [&str; 9] = ["()", "[]", "{}", "||", "‖‖", "⟨⟩", "⌊⌋", "⌈⌉", "[)"];
    const SIMPLE: [&str; 7] = [
        "<mi>a</mi>",
        "<mi>b</mi>",
        "<mn>0</mn>",
        "<mi>y</mi>",
        "<mn>1</mn>",
        "<mi>h</mi>",
        "<mn>12</mn>",
    ];
    const CELLS: [&str; 17] = [
        "<mi>a</mi>",
        "<mn>0</mn>",
        "<mrow><mo>−</mo><mn>1</mn></mrow>",
        "<msub><mi>a</mi><mrow><mi>i</mi><mi>j</mi></mrow></msub>",
        "<msup><mi>x</mi><mn>2</mn></msup>",
        "<mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow>",
        "<mi>⋯</mi>",
        "<mn>12</mn>",
        "<mi>λ</mi>",
        "<mrow><mi>cos</mi><mi>θ</mi></mrow>",
        "<mfrac><mn>1</mn><mn>2</mn></mfrac>",
        "",
        "<mrow><mn>2</mn><mi>k</mi></mrow>",
        "<msqrt><mn>3</mn></msqrt>",
        "<mrow><mi>f</mi><mo>(</mo><mi>y</mi><mo>)</mo></mrow>",
        "<mtext>if odd</mtext>",
        "<msubsup><mi>y</mi><mi>j</mi><mn>2</mn></msubsup>",
    ];
    // A matrix, a column, a determinant's row and a binomial, `@` in each.
    const AROUND: [&str; 5] = [
        "<mrow><mo>(</mo><mtable><mtr><mtd>@</mtd><mtd>#</mtd></mtr>\
         <mtr><mtd>#</mtd><mtd><mn>1</mn></mtd></mtr></mtable><mo>)</mo></mrow>",
        "<mrow><mo>[</mo><mtable><mtr><mtd><mi>x</mi></mtd></mtr><mtr><mtd>@</mtd></mtr></mtable>\
         <mo>]</mo></mrow>",
        "<mrow><mo>|</mo><mtable><mtr><mtd>#</mtd><mtd>@</mtd></mtr></mtable><mo>|</mo></mrow>",
        "<mrow><mo>(</mo><mfrac linethickness=\"0\">@#</mfrac><mo>)</mo></mrow>",
        "<mrow><mo>(</mo><mfrac linethickness=\"0\">#@</mfrac><mo>)</mo></mrow>",
    ];
    let after = "<mo>≤</mo><mi>y</mi>";
    let (mut simple, mut cell) = (turns(&SIMPLE, 5), turns(&CELLS, 5));
    let mut matrices = Vec::new();
    let sizes = (1..=4).flat_map(|rows| (1..=4).map(move |columns| (rows, columns)));
    for (rows, columns) in sizes.filter(|(rows, columns)| rows * columns > 1) {
        for fences in FENCES {
            let display = if matrices.len() % 4 == 0 {
                " display=\"block\""
            } else {
                ""
            };
            let plain = fenced(fences, &table(rows, columns, &mut simple));
            let mixed = fenced(fences, &table(rows, columns, &mut cell));
            matrices.push(format!("<math{display}>{plain}{after}</math>"));
            matrices.push(format!(
                "<math{display}><mi>A</mi><mo>=</mo>{mixed}{after}</math>"
            ));
        }
    }
    let mut grids = Vec::new();
    for (rows, columns) in (2..=5).flat_map(|rows| (1..=3).map(move |columns| (rows, columns))) {
        for step in [3, 5, 7] {
            let cases = table(rows, columns, &mut turns(&CELLS, step));
            grids.push(format!("<mi>f</mi><mo>≤</mo>{}", fenced("{", &cases)));
        }
    }
    let mut leaf = turns(&LEAVES, 3);
    let mut put = |around: &str, inside: &str| {
        let beside = if around.contains('#') { leaf() } else { "" };
        around.replace('#', beside).replace('@', inside)
    };
    for around in STACKS.iter().chain(&AROUND) {
        for (fences, rows, columns) in [("()", 2, 2), ("[]", 2, 1), ("||", 3, 3), ("()", 1, 3)] {
            let inside = fenced(fences, &table(rows, columns, &mut simple));
            grids.push(format!("{}{after}", put(around, &inside)));
        }
        for binomial in &AROUND[3..] {
            let inside = put(binomial, LEAVES[grids.len() % LEAVES.len()]);
            grids.push(format!("{}{after}", put(around, &inside)));
        }
    }
    for around in AROUND {
        for stack in STACKS {
            let inside = put(stack, LEAVES[grids.len() % LEAVES.len()]);
            grids.push(format!("{}{after}", put(around, &inside)));
        }
    }
    matrices.extend(both_ways(grids));
    matrices
}

/// A document laid out from `body`, its formulas set in the committed
/// mathematics face where `face` is one and in the faces of the build where
/// it is not.
#[cfg(feature = "html")]
#[track_caller]
fn laid_out(face: Option<&MathFace>, body: &str) -> Document {
    let style = face.map_or(String::new(), |face| {
        format!(
            "@font-face {{ font-family: Face; src: url({}) }} math {{ font-family: Face }}",
            data_url(&face.sfnt)
        )
    });
    let markup = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><title>t</title><style>{style}</style></head>\
         <body>{body}</body></html>"
    );
    let (builder, _) =
        DocumentBuilder::from_html(&markup, "", PageBox::new(612.0, 792.0)).expect("a document");
    written_support::authored("formulas", builder.finish())
}

/// `formula` in its `math` element.
fn math(formula: &Formula, display: bool) -> String {
    let display = if display { " display=\"block\"" } else { "" };
    format!("<math{display}>{}</math>", formula.mathml)
}

/// The character at `at`, and every character's place, white space aside.
fn places(text: &TextPage) -> impl Iterator<Item = (TextPosition, &tinker_pdf::TextChar)> {
    text.blocks().iter().enumerate().flat_map(|(block, lines)| {
        lines
            .lines
            .iter()
            .enumerate()
            .flat_map(move |(line, chars)| {
                let place = move |(char, c)| (TextPosition { block, line, char }, c);
                chars.chars.iter().enumerate().map(place)
            })
    })
}

/// The characters at `chars`, as they read.
fn read(text: &TextPage, chars: &[TextPosition]) -> String {
    let at = |at: &TextPosition| {
        text.blocks()[at.block].lines[at.line].chars[at.char]
            .text
            .clone()
    };
    chars.iter().map(at).collect()
}

/// The marked-content sequences `kids` enclose on page `index`.
fn sequences(kids: &[StructKid], index: u32, found: &mut BTreeSet<u32>) {
    for kid in kids {
        match kid {
            StructKid::Content { page, mcid, .. } if *page == Some(index) => {
                found.insert(*mcid);
            }
            StructKid::Element(element) => sequences(&element.kids, index, found),
            _ => {}
        }
    }
}

/// Whether the `math` element of a `/Formula` is a displayed one.
fn is_displayed(formula: &StructElement) -> bool {
    formula.kids.iter().any(|kid| match kid {
        StructKid::Element(math) => math
            .namespace_attributes
            .iter()
            .any(|owned| owned.get("display") == Some("block")),
        _ => false,
    })
}

/// A formula as the structure tree of its document has it on a page.
struct Known {
    /// Which of the document's it is.
    which: usize,
    display: bool,
    chars: Vec<TextPosition>,
}

/// The formulas of each page as the document's structure tree has them, in the
/// page's order.
fn known(document: &Document) -> Vec<Vec<Known>> {
    let formulas = mathml_support::formulas(document);
    let on_page = |index: u32| {
        let text = document.page(index).expect("a page").text();
        let mut known: Vec<Known> = formulas
            .iter()
            .enumerate()
            .map(|(which, formula)| {
                let mut own = BTreeSet::new();
                sequences(&formula.kids, index, &mut own);
                let chars = places(&text)
                    .filter(|(_, c)| c.mcid.is_some_and(|mcid| own.contains(&mcid)))
                    .filter(|(_, c)| !c.text.trim().is_empty())
                    .map(|(at, _)| at)
                    .collect();
                Known {
                    which,
                    display: is_displayed(formula),
                    chars,
                }
            })
            .filter(|known| !known.chars.is_empty())
            .collect();
        known.sort_by(|a, b| a.chars.cmp(&b.chars));
        known
    };
    (0..document.page_count()).map(on_page).collect()
}

/// The zones of page `index`, read from what it draws alone.
fn hidden(document: &Document, index: u32) -> Vec<MathZone> {
    let options = MathOptions {
        hide_structure: true,
    };
    document.page(index).expect("a page").math(&options)
}

/// Holds the zones of every page of `document` to its formulas.
#[track_caller]
fn assert_zones_are_the_formulas(document: &Document) -> usize {
    let mut formulas = 0;
    for (index, known) in (0..).zip(known(document)) {
        let text = document.page(index).expect("a page").text();
        let tell = |(display, chars): &(bool, Vec<TextPosition>)| {
            let display = if *display { "displayed" } else { "inline" };
            format!("{display} {}", read(&text, chars))
        };
        let known: Vec<(bool, Vec<TextPosition>)> = known
            .into_iter()
            .map(|known| (known.display, known.chars))
            .collect();
        let zones: Vec<(bool, Vec<TextPosition>)> = hidden(document, index)
            .into_iter()
            .map(|zone| {
                assert_eq!(zone.source, MathSource::Inferred);
                assert_eq!(zone.warnings, []);
                (zone.display, zone.chars)
            })
            .collect();
        let known_text: Vec<String> = known.iter().map(tell).collect();
        let zone_text: Vec<String> = zones.iter().map(tell).collect();
        assert_eq!(zone_text, known_text, "page {index}");
        assert_eq!(zones, known, "page {index}, by their places");
        formulas += known.len();
    }
    formulas
}

/// Lays `sources` out, each a `math` element, the displayed ones between
/// paragraphs and the others in sentences, and gives `hold` each with what is
/// read of it: from what its page draws alone, and from the structure that
/// states it.
#[cfg(feature = "html")]
#[track_caller]
fn read_each(face: Option<&MathFace>, sources: &[String], mut hold: impl FnMut(usize, &MathZone)) {
    let body: String = sources
        .iter()
        .map(|source| {
            if source.starts_with("<math display") {
                format!("<p>Words before it.</p>{source}")
            } else {
                format!("<p>The value of {source} is given.</p>")
            }
        })
        .collect();
    let document = laid_out(face, &body);
    let (mut inferred, mut stated) = (0, 0);
    for (index, known) in (0..).zip(known(&document)) {
        let zones = hidden(&document, index);
        assert_eq!(zones.len(), known.len(), "page {index}");
        for (zone, known) in zones.iter().zip(&known) {
            let source = &sources[known.which];
            assert_eq!(zone.chars, known.chars, "{source}");
            assert_eq!(zone.warnings, [], "{source}");
            assert!(zone.tree.is_some(), "not read: {source}");
            hold(known.which, zone);
            inferred += 1;
        }
        let page = document.page(index).expect("a page");
        for (zone, known) in page.math(&MathOptions::default()).iter().zip(&known) {
            assert_eq!(zone.source, MathSource::Stated);
            hold(known.which, zone);
            stated += 1;
        }
    }
    assert_eq!((inferred, stated), (sources.len(), sources.len()));
}

/// Holds what is read of each of `sources` to its MathML, and the LaTeX of the
/// two readings to one another.
#[cfg(feature = "html")]
#[track_caller]
fn assert_read_back(face: Option<&MathFace>, sources: &[String]) {
    let form = |markup: &str| canonical(markup).expect("well formed");
    let mut latex: Vec<Option<String>> = vec![None; sources.len()];
    read_each(face, sources, |which, zone| {
        let source = &sources[which];
        let tree = zone.mathml().expect("a tree");
        assert_eq!(form(&tree), form(source));
        let written = zone.latex().expect("a tree");
        assert_latex_is_whole(&written);
        let other = latex[which].get_or_insert_with(|| written.clone());
        assert_eq!(*other, written, "{source}");
    });
}

/// Holds `latex` to what a reader of it needs of any: every group, every pair of
/// tall delimiters and every array closed in the order they open, and a formula's
/// own `\\[` or `\\(` with them.
#[track_caller]
fn assert_latex_is_whole(latex: &str) {
    let mut open: Vec<&str> = Vec::new();
    let mut rest = latex;
    while let Some(at) = rest.find(['{', '}', '\\']) {
        rest = &rest[at..];
        let name = rest[1..].find(|c: char| !c.is_ascii_alphabetic());
        // A brace, a sign the format writes after a backslash, or a name.
        let taken = match (rest.starts_with('\\'), name) {
            (false, _) => 1,
            (true, Some(0)) => 2,
            (true, name) => 1 + name.unwrap_or(rest.len() - 1),
        };
        let (token, after) = rest.split_at(taken);
        rest = after;
        let closes = match token {
            "{" | "\\[" | "\\(" | "\\left" | "\\begin" => {
                open.push(token);
                continue;
            }
            "}" => "{",
            "\\]" => "\\[",
            "\\)" => "\\(",
            "\\right" => "\\left",
            "\\end" => "\\begin",
            _ => continue,
        };
        assert_eq!(open.pop(), Some(closes), "{latex}");
    }
    assert_eq!(open, Vec::<&str>::new(), "{latex}");
}

/// Whether a formula holds what the standard faces cannot draw.
fn is_undrawn_without_a_face(mathml: &str) -> bool {
    mathml.contains(['ℝ', '𝔽', '⏞', '⏟'])
}

/// The same, or nothing that says it is one where they draw it.
fn is_lost_without_a_face(formula: &Formula) -> bool {
    let tells = |c| matches!(c, '\u{2190}'..='\u{22FF}');
    is_undrawn_without_a_face(formula.mathml)
        || !(formula.mathml.contains(tells) || formula.mathml.contains("<msqrt>"))
}

/// The glyphs of the Symbol face the drawn pages show, by their names in the
/// face, with their advances (Adobe's metrics of the standard fourteen): the
/// codes `(!)`, `(")` and so on.
const SYMBOLS: [(&str, u16); 15] = [
    ("element", 713),
    ("lessequal", 549),
    ("summation", 713),
    ("radical", 549),
    ("parenlefttp", 384),
    ("parenleftex", 384),
    ("parenleftbt", 384),
    ("parenrighttp", 384),
    ("parenrightex", 384),
    ("parenrightbt", 384),
    ("alpha", 631),
    ("minus", 549),
    ("bracelefttp", 494),
    ("braceleftmid", 494),
    ("braceleftbt", 494),
];

/// A page of the content `content`, 612 by 792 points, with Times-Roman as
/// `/R`, Times-Italic as `/I` and [`SYMBOLS`] as `/S`.
#[track_caller]
fn drawn(content: &str) -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"R", b"Times-Roman"));
    assert!(builder.add_base_font(b"I", b"Times-Italic"));
    let (names, widths): (Vec<&str>, Vec<u16>) = SYMBOLS.into_iter().unzip();
    assert!(builder.add_named_font(b"S", b"Symbol", b'!', &names, &widths));
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    written_support::authored("drawn", builder.finish())
}

/// [`drawn`]'s page with the faces of the build, and with those of a host that
/// answers every name with one face, whose glyphs are twice as large as any the
/// page was written for.
#[track_caller]
fn drawn_by_any(content: &str) -> [Document; 2] {
    struct One(Arc<Vec<u8>>);
    impl FontProvider for One {
        fn substitute(&self, _request: &FontRequest) -> Option<Arc<Vec<u8>>> {
            Some(Arc::clone(&self.0))
        }
    }
    let one = Arc::new(One(Arc::new(MathFace::committed().twice_as_large())));
    [drawn(content), drawn(content).with_fonts(one)]
}

/// The zones of [`drawn`]'s page, as they read.
#[track_caller]
fn zones_of(content: &str) -> Vec<String> {
    let document = drawn(content);
    let text = document.page(0).expect("a page").text();
    hidden(&document, 0)
        .iter()
        .map(|zone| read(&text, &zone.chars))
        .collect()
}

/// FT-34.2's exit: every formula this engine lays out is one zone holding its
/// characters and no other, displayed where it stands alone and inline where
/// it stands in a sentence; prose is none; and a zone past the cap is named
/// and not read.
#[cfg(feature = "html")]
#[test]
fn zones_are_found_on_generated_formulas() {
    let face = MathFace::committed();

    let displayed: String = formulas()
        .map(|formula| format!("<p>Words before it.</p>{}", math(formula, true)))
        .collect();
    let document = laid_out(Some(&face), &displayed);
    assert_eq!(assert_zones_are_the_formulas(&document), formulas().count());

    // In a sentence, before a word and before its punctuation.
    let inline: String = formulas()
        .map(|formula| {
            let math = math(formula, false);
            format!("<p>The value of {math} is given. Let it be {math}, and go on.</p>")
        })
        .collect();
    let document = laid_out(Some(&face), &inline);
    assert_eq!(
        assert_zones_are_the_formulas(&document),
        2 * formulas().count()
    );

    // Prose, with what a sentence borrows from mathematics.
    let prose = "<h1>1. Of x and y</h1>\
        <p>A note<sup>1</sup> and another<sup>2, 3</sup>; the 2<sup>nd</sup> of H<sub>2</sub>O.</p>\
        <p>It is −5 °C, or 23 °F ± 2, at a price of $4.50 (50% off) – see §3.2, p. 12…</p>\
        <p>“Quoted,” said ‘he’ — e.g. a/b, and/or, C++, #1 &amp; #2, 5′10″, ½ cup, 3 × 4 cm.</p>\
        <ul><li>One</li><li>Two [sic]</li></ul>\
        <p>x = 1 + 2</p><p>f(x) = 2x, i.e. {x | x &gt; 0} and a &lt; b.</p>\
        <table border=\"1\"><tr><td>1</td><td>2</td></tr><tr><td>3</td><td>4</td></tr></table>\
        <p>1 Notes at the foot † and ‡, 2020–2021, №&nbsp;5, © 2020, €10.</p>";
    let document = laid_out(None, prose);
    for index in 0..document.page_count() {
        let page = document.page(index).expect("a page");
        for hide_structure in [false, true] {
            let zones = page.math(&MathOptions { hide_structure });
            let text = page.text();
            let zones: Vec<String> = zones.iter().map(|zone| read(&text, &zone.chars)).collect();
            assert_eq!(zones, Vec::<String>::new());
        }
    }

    // A row of `x∈` as long as the cap, and one glyph longer: the zone past
    // it is named with its glyphs, and nothing of it is dropped.
    for glyphs in [MAX_MATH_GLYPHS, MAX_MATH_GLYPHS + 1] {
        let mut content = String::from("BT 1 0 0 1 10 400 Tm ");
        for at in 0..glyphs {
            // Both faces at a size that sets the whole of the row on the page.
            content += if at % 2 == 0 {
                "/I 0.2 Tf (x) Tj "
            } else {
                "/S 0.2 Tf (!) Tj "
            };
        }
        content += "ET";
        let zones = hidden(&drawn(&content), 0);
        let refused = [MathWarning::ZoneTooLarge { glyphs }];
        let warned: &[MathWarning] = if glyphs > MAX_MATH_GLYPHS {
            &refused
        } else {
            &[]
        };
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].chars.len(), glyphs);
        assert_eq!(zones[0].warnings, warned);
    }
}

/// FT-34.3's exit: every formula of tokens and scripts, and every way scripts
/// nest three deep, reads back to its MathML from what its page draws and from
/// the structure that states it, with a mathematics face and in the standard
/// ones.
#[cfg(feature = "html")]
#[test]
fn scripts_read_back_to_their_mathml() {
    let face = MathFace::committed();
    for display in [true, false] {
        let written = |formula: &Formula| math(formula, display);
        let rows = || SCRIPTS.iter().chain(&ROWS);
        assert_read_back(Some(&face), &rows().map(written).collect::<Vec<_>>());
        let plain = rows().filter(|formula| !is_lost_without_a_face(formula));
        assert_read_back(None, &plain.map(written).collect::<Vec<_>>());
    }
    // A document of all of them would be read whole for each of its pages.
    for nested in nested_scripts().chunks(72) {
        assert_read_back(Some(&face), nested);
        assert_read_back(None, nested);
    }
}

/// FT-34.4's exit: every formula of fractions, radicals, large operators and
/// what stands over and under others, and every way two of those nest, reads
/// back to its MathML, and so do those three deep that are taken in turn.
#[cfg(feature = "html")]
#[test]
fn fractions_radicals_and_operators_read_back() {
    let face = MathFace::committed();
    for display in [true, false] {
        let written = |formula: &Formula| math(formula, display);
        assert_read_back(
            Some(&face),
            &STACKED.iter().map(written).collect::<Vec<_>>(),
        );
        let plain = STACKED
            .iter()
            .filter(|formula| !is_lost_without_a_face(formula));
        assert_read_back(None, &plain.map(written).collect::<Vec<_>>());
    }
    let mut nests = nested_stacks(2, 1);
    nests.extend(nested_stacks(3, 41));
    for nested in nests.chunks(72) {
        assert_read_back(Some(&face), nested);
    }
    nests.retain(|nested| !is_undrawn_without_a_face(nested));
    for nested in nests.chunks(72) {
        assert_read_back(None, nested);
    }
}

/// FT-34.5's exit: matrices, cases and fenced expressions, those written out and
/// those [`grids`] generates, read back to their MathML, the generated ones in the
/// standard faces taken in turn.
#[cfg(feature = "html")]
#[test]
fn matrices_and_fences_read_back() {
    let face = MathFace::committed();
    for display in [true, false] {
        let written = |formula: &Formula| math(formula, display);
        assert_read_back(Some(&face), &GRIDS.iter().map(written).collect::<Vec<_>>());
        let plain = GRIDS
            .iter()
            .filter(|formula| !is_lost_without_a_face(formula));
        assert_read_back(None, &plain.map(written).collect::<Vec<_>>());
    }
    let mut grids = grids();
    for grids in grids.chunks(72) {
        assert_read_back(Some(&face), grids);
    }
    // The standard faces have no glyph for these two either.
    grids.retain(|grid| !is_undrawn_without_a_face(grid) && !grid.contains(['‖', '⋯']));
    let some: Vec<String> = grids.into_iter().step_by(3).collect();
    for grids in some.chunks(72) {
        assert_read_back(None, grids);
    }
}

/// FT-34.6's exit: the LaTeX of every formula of the file, of what its page draws
/// and of the structure that states it, is what is written beside its MathML by
/// hand.
#[cfg(feature = "html")]
#[test]
fn latex_is_written_from_the_tree() {
    let face = MathFace::committed();
    for display in [true, false] {
        for face in [Some(&face), None] {
            let is_read = |formula: &&Formula| face.is_some() || !is_lost_without_a_face(formula);
            let known: Vec<&Formula> = formulas().filter(is_read).collect();
            let sources: Vec<String> = known.iter().map(|formula| math(formula, display)).collect();
            read_each(face, &sources, |which, zone| {
                let expected = if display {
                    format!("\\[ {} \\]", known[which].displayed)
                } else {
                    format!("\\( {} \\)", known[which].inline)
                };
                assert_eq!(zone.latex(), Some(expected), "{}", sources[which]);
            });
        }
    }
}

/// Scripts at the sizes and the heights TeX gives them (seven tenths of their
/// base and then half, raised by 3.63 to 4.13 and lowered by 1.5 to 2.47 at ten
/// points) read as well: nothing the reader takes from a page is this engine's
/// own way of placing them.
#[test]
fn scripts_another_writer_places_are_read() {
    // Each run of a face at a size, from the left, by where its line stands
    // over the row's own and how far on the next starts.
    let runs: [(&str, f64, f64, f64, &str); 21] = [
        ("I", 10.0, 0.0, 4.44, "x"),
        ("R", 7.0, 4.13, 0.0, "2"),
        ("I", 7.0, -2.47, 2.45, "i"),
        ("R", 10.0, 0.0, 7.86, "+"),
        ("I", 10.0, 0.0, 5.0, "a"),
        ("I", 7.0, -1.5, 3.5, "n"),
        ("S", 7.0, -1.5, 3.84, ","),
        ("R", 7.0, -1.5, 4.0, "1"),
        ("S", 10.0, 0.0, 9.9, "!"),
        ("R", 10.0, 0.0, 3.33, "\\("),
        ("I", 10.0, 0.0, 4.9, "y"),
        ("I", 7.0, 3.63, 3.5, "b"),
        ("I", 5.0, 5.15, 2.6, "k"),
        ("R", 10.0, 0.0, 3.33, "\\)"),
        ("I", 7.0, 3.63, 3.6, "q"),
        ("S", 10.0, 0.0, 8.2, "\""),
        ("I", 10.0, 0.0, 7.6, "U"),
        ("I", 7.0, -1.5, 3.11, "e"),
        ("I", 5.0, -2.5, 1.4, "j"),
        ("I", 5.0, -2.5, 1.4, "i"),
        ("R", 10.0, 0.0, 5.0, "3"),
    ];
    let (mut content, mut at) = (String::from("BT "), 100.0);
    for (font, size, over, on, text) in runs {
        // An operator stands a space from what it follows.
        let space = if ["+", "!", "\""].contains(&text) {
            2.5
        } else {
            0.0
        };
        let (x, y) = (at + space, 500.0 + over);
        content += &format!("/{font} {size} Tf 1 0 0 1 {x} {y} Tm ({text}) Tj ");
        at = x + on;
    }
    content += "ET";
    for document in drawn_by_any(&content) {
        let zones = hidden(&document, 0);
        assert_eq!(zones.len(), 1);
        let tree = zones[0].mathml().expect("a tree");
        assert_eq!(
            canonical(&tree).expect("well formed"),
            "<math display=\"block\">\
             <msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup><mo>+</mo>\
             <msub><mi>a</mi><mrow><mi>n</mi><mo>−</mo><mn>1</mn></mrow></msub><mo>∈</mo>\
             <msup><mrow><mo>(</mo><msup><mi>y</mi><msup><mi>b</mi><mi>k</mi></msup></msup><mo>)</mo>\
             </mrow><mi>q</mi></msup><mo>≤</mo>\
             <msub><mi>U</mi><msub><mi>e</mi><mrow><mi>j</mi><mi>i</mi></mrow></msub></msub>\
             <mn>3</mn></math>"
        );
    }
}

/// A formula of fractions, a radical, a sum, a line and an accent where TeX puts
/// them at ten points reads as well: a displayed numerator raised by 6.77 and its
/// denominator lowered by 6.86, those of a fraction in the text by 3.94 and 3.45,
/// their bar four tenths thick on an axis of 2.5; limits 1.94 over their sum and
/// 1.67 under it; and a line 1.2 clear of what it is drawn over.
#[test]
fn stacks_another_writer_places_are_read() {
    // Each run of a face at a size, where it starts and where its line stands.
    let runs: [(&str, f64, f64, f64, &str); 23] = [
        ("I", 10.0, 0.0, 0.0, "x"),
        ("S", 10.0, 7.22, 0.0, "\""),
        ("I", 10.0, 16.69, 6.77, "a"),
        ("R", 10.0, 23.91, 6.77, "+"),
        ("S", 10.0, 31.77, 6.77, "$"),
        ("I", 10.0, 37.26, 6.77, "b"),
        ("R", 10.0, 24.48, -6.86, "2"),
        ("I", 10.0, 29.48, -6.86, "n"),
        ("R", 10.0, 45.68, 0.0, "+"),
        ("R", 7.0, 54.74, 3.94, "1"),
        ("R", 7.0, 54.74, -3.45, "2"),
        ("S", 14.0, 61.11, -2.01, "#"),
        ("I", 7.0, 64.35, 10.52, "n"),
        ("I", 7.0, 61.4, -9.92, "i"),
        ("R", 7.0, 63.35, -9.92, "="),
        ("R", 7.0, 67.3, -9.92, "1"),
        ("I", 10.0, 72.76, 0.0, "x"),
        ("I", 10.0, 77.2, 0.0, "y"),
        ("S", 10.0, 84.42, 0.0, "!"),
        ("I", 10.0, 94.33, 0.0, "U"),
        ("I", 10.0, 101.55, 0.0, "y"),
        ("R", 10.0, 102.36, 0.0, "\\210"),
        ("R", 10.0, 105.99, 0.0, "."),
    ];
    // The bars, each from and to where along the line and how far over it.
    let bars = [
        (16.69, 42.26, 2.5),
        (37.26, 42.26, 15.74),
        (54.74, 58.24, 2.5),
        (72.76, 81.64, 5.81),
    ];
    let mut content = String::from("BT ");
    for (font, size, x, y, text) in runs {
        let (x, y) = (x + 100.0, y + 500.0);
        content += &format!("/{font} {size} Tf 1 0 0 1 {x} {y} Tm ({text}) Tj ");
    }
    content += "ET ";
    for (from, to, over) in bars {
        let (x, y) = (from + 100.0, over + 500.0 - 0.2);
        content += &format!("{x} {y} {} 0.4 re f ", to - from);
    }
    for document in drawn_by_any(&content) {
        let zones = hidden(&document, 0);
        assert_eq!(zones.len(), 1);
        let tree = zones[0].mathml().expect("a tree");
        assert_eq!(
            canonical(&tree).expect("well formed"),
            "<math display=\"block\"><mi>x</mi><mo>≤</mo>\
             <mfrac><mrow><mi>a</mi><mo>+</mo><msqrt><mi>b</mi></msqrt></mrow>\
             <mrow><mn>2</mn><mi>n</mi></mrow></mfrac><mo>+</mo><mfrac><mn>1</mn><mn>2</mn></mfrac>\
             <munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>\
             <mover accent=\"true\"><mrow><mi>x</mi><mi>y</mi></mrow><mo>¯</mo></mover><mo>∈</mo>\
             <mi>U</mi><mover accent=\"true\"><mi>y</mi><mo>ˆ</mo></mover><mo>.</mo></math>"
        );
    }
}

/// Matrices, cases and binomials where TeX puts them at ten points read as well:
/// rows 12 apart with nothing between a matrix and its delimiters and 10 between
/// its columns, a row of cases 14.4 under the last, all about an axis of 2.5; the
/// rows of a displayed binomial raised by 6.77 and lowered by 6.86, those of one in
/// the text by 4.44 and 3.45; and delimiters built of the Symbol face's parts or
/// drawn as one large glyph, 24 points tall in a display and 12 about one row.
#[test]
fn grids_another_writer_places_are_read() {
    // Each run of a face at a size, by where it is on the page.
    let runs: [(&str, f64, f64, f64, &str); 46] = [
        ("I", 10.0, 100.0, 500.0, "x"),
        ("S", 10.0, 107.22, 500.0, "\""),
        ("S", 10.0, 115.49, 505.43, "%"),
        ("S", 10.0, 115.49, 493.24, "'"),
        ("I", 10.0, 121.83, 506.1, "a"),
        ("I", 10.0, 139.33, 506.1, "b"),
        ("R", 10.0, 146.55, 506.1, "+"),
        ("R", 10.0, 154.41, 506.1, "1"),
        ("R", 10.0, 119.33, 494.1, "12"),
        ("I", 10.0, 145.9, 494.1, "d"),
        ("I", 7.0, 150.9, 492.6, "i"),
        ("S", 10.0, 159.41, 505.43, "\\("),
        ("S", 10.0, 159.41, 493.24, "*"),
        ("R", 10.0, 165.47, 500.0, "+"),
        ("R", 28.14, 173.33, 495.48, "\\("),
        ("I", 10.0, 182.7, 506.77, "n"),
        ("I", 10.0, 182.98, 493.14, "k"),
        ("R", 28.14, 187.7, 495.48, "\\)"),
        ("I", 10.0, 100.0, 440.0, "f"),
        ("S", 10.0, 105.56, 440.0, "!"),
        ("S", 10.0, 115.47, 448.35, "-"),
        ("S", 10.0, 115.47, 438.25, "."),
        ("S", 10.0, 115.47, 428.15, "/"),
        ("I", 10.0, 120.41, 446.82, "x"),
        ("I", 10.0, 140.34, 446.82, "y"),
        ("S", 10.0, 147.56, 446.82, "\""),
        ("R", 10.0, 155.83, 446.82, "2"),
        ("S", 10.0, 120.41, 432.42, ","),
        ("I", 10.0, 125.9, 432.42, "x"),
        ("I", 10.0, 140.34, 432.42, "y"),
        ("S", 10.0, 147.56, 432.42, "!"),
        ("I", 10.0, 157.47, 432.42, "U"),
        ("I", 10.0, 100.0, 390.0, "x"),
        ("S", 10.0, 107.22, 390.0, "\""),
        ("R", 14.07, 115.49, 388.99, "\\("),
        ("R", 10.0, 120.17, 390.1, "1"),
        ("R", 10.0, 135.17, 390.1, "0"),
        ("S", 10.0, 150.17, 390.1, ","),
        ("R", 10.0, 155.66, 390.1, "2"),
        ("R", 14.07, 160.66, 388.99, "\\)"),
        ("S", 10.0, 168.13, 390.0, "!"),
        ("R", 14.07, 178.04, 388.99, "\\("),
        ("I", 7.0, 182.72, 394.44, "n"),
        ("R", 7.0, 182.72, 386.55, "2"),
        ("R", 14.07, 186.22, 388.99, "\\)"),
        ("R", 10.0, 194.0, 390.0, "."),
    ];
    let mut content = String::from("BT ");
    for (font, size, x, y, text) in runs {
        // The first delimiter's two parts are said to be the one character.
        let (before, after) = match text {
            "%" => ("/Span <</ActualText (\\()>> BDC ", ""),
            "'" => ("", "EMC "),
            _ => ("", ""),
        };
        content += before;
        content += &format!("/{font} {size} Tf 1 0 0 1 {x} {y} Tm ({text}) Tj ");
        content += after;
    }
    content += "ET";
    for document in drawn_by_any(&content) {
        let zones = hidden(&document, 0);
        let trees: Vec<String> = zones
            .iter()
            .map(|zone| canonical(&zone.mathml().expect("a tree")).expect("well formed"))
            .collect();
        assert_eq!(
            trees,
            [
                "<math display=\"block\"><mi>x</mi><mo>≤</mo>\
                 <mo>(</mo><mtable><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi><mo>+</mo><mn>1</mn></mtd></mtr>\
                 <mtr><mtd><mn>12</mn></mtd><mtd><msub><mi>d</mi><mi>i</mi></msub></mtd></mtr></mtable>\
                 <mo>)</mo><mo>+</mo>\
                 <mo>(</mo><mfrac linethickness=\"0\"><mi>n</mi><mi>k</mi></mfrac><mo>)</mo></math>",
                "<math display=\"block\"><mi>f</mi><mo>∈</mo>\
                 <mo>{</mo><mtable><mtr><mtd><mi>x</mi></mtd><mtd><mi>y</mi><mo>≤</mo><mn>2</mn></mtd></mtr>\
                 <mtr><mtd><mo>−</mo><mi>x</mi></mtd><mtd><mi>y</mi><mo>∈</mo><mi>U</mi></mtd></mtr>\
                 </mtable></math>",
                "<math display=\"block\"><mi>x</mi><mo>≤</mo>\
                 <mo>(</mo><mtable><mtr><mtd><mn>1</mn></mtd><mtd><mn>0</mn></mtd>\
                 <mtd><mo>−</mo><mn>2</mn></mtd></mtr></mtable><mo>)</mo><mo>∈</mo>\
                 <mo>(</mo><mfrac linethickness=\"0\"><mi>n</mi><mn>2</mn></mfrac><mo>)</mo><mo>.</mo></math>",
            ]
        );
        // A delimiter goes as far as its parts do: the top one 9.26 over its line and
        // the last 2.93 under its own.
        let (_, y0, _, y1) = zones[0].quad.bounds();
        assert!(
            (y0 - 490.31).abs() < 0.01 && (y1 - 514.69).abs() < 0.01,
            "{:?}",
            zones[0].quad
        );
    }
}

/// What nests deeper than a tree does is its tokens side by side, all of them,
/// and the zone says so.
#[test]
fn a_formula_nested_past_its_depth_says_so() {
    let fences = 1_900;
    let mut content = String::from("BT 1 0 0 1 10 400 Tm /R 0.2 Tf ");
    content += &format!("({}) Tj ", "\\(".repeat(fences));
    content += "/I 0.2 Tf (x) Tj /S 0.2 Tf (!) Tj /I 0.2 Tf (y) Tj /R 0.2 Tf ";
    content += &format!("({}) Tj ET", "\\)".repeat(fences));
    let zones = hidden(&drawn(&content), 0);
    assert_eq!(zones.len(), 1);
    assert_eq!(zones[0].warnings, [MathWarning::NestedTooDeep]);
    let markup = zones[0].mathml().expect("a tree");
    assert_eq!(markup.matches("<mo>(</mo>").count(), fences);
    assert_eq!(markup.matches("<mo>)</mo>").count(), fences);
    assert!(canonical(&markup).is_some(), "no deeper than the cap");
}

/// A formula drawn up the page is read as it stands: its zone holds its
/// characters and nothing of the line it crosses, and its box is where they
/// are on the page.
#[test]
fn a_formula_turned_a_quarter_is_read() {
    let content = "BT /R 12 Tf 1 0 0 1 72 400 Tm (Words along the page) Tj ET \
                   BT 0 1 -1 0 60 300 Tm /I 12 Tf (x) Tj /S 12 Tf (\") Tj /R 12 Tf (2) Tj \
                   /R 7 Tf 5 Ts (3) Tj ET";
    assert_eq!(zones_of(content), ["x≤23"]);
    let zone = &hidden(&drawn(content), 0)[0];
    let (x0, y0, x1, y1) = zone.quad.bounds();
    assert!(zone.display, "nothing else is on its line");
    // It is a line high from left to right, its baseline at 60, and runs up
    // from 300: Times' `x`, Symbol's `≤` and two of Times' digits.
    let long = 12.0 * (0.444 + 0.549 + 0.5) + 7.0 * 0.5;
    assert!(
        (44.0..55.0).contains(&x0) && (60.0..61.0).contains(&x1),
        "{zone:?}"
    );
    assert!((y0 - 300.0).abs() < 1.0 && (y1 - 300.0 - long).abs() < 1.0);

    // A line at any other angle is no formula's here.
    let leaning = content.replace("0 1 -1 0 60 300", "0.8 0.6 -0.6 0.8 60 300");
    assert_eq!(zones_of(&leaning), Vec::<String>::new());
}

/// A delimiter drawn as the parts of the Symbol face is one fence, and what
/// stands between it and its partner is the formula's, words too.
#[test]
fn the_parts_of_a_delimiter_are_one_fence() {
    // Each side is a top, a middle and a foot, lapping a little: a part is
    // 12 to 15 points tall at this size.
    let mut content = String::from("BT /S 12 Tf ");
    for (x, parts) in [(100.0, ['%', '&', '\'']), (150.0, ['(', ')', '*'])] {
        for (at, part) in parts.into_iter().enumerate() {
            let escape = if "()".contains(part) { "\\" } else { "" };
            let y = 420.0 - 11.1 * at as f64;
            content += &format!("1 0 0 1 {x} {y} Tm ({escape}{part}) Tj ");
        }
    }
    content += "/R 12 Tf 1 0 0 1 108 414 Tm (one) Tj 1 0 0 1 108 398 Tm (two) Tj \
                1 0 0 1 160 406 Tm (follows) Tj ET";
    let zones = zones_of(&content);
    assert_eq!(zones.len(), 1, "{zones:?}");
    let mut letters: Vec<char> = zones[0].chars().filter(char::is_ascii_alphabetic).collect();
    letters.sort_unstable();
    assert_eq!(letters.iter().collect::<String>(), "enootw");
    assert_eq!(zones[0].chars().count(), 12);
}

/// The lines of a ruled table divide no fraction, and a formula in a cell is
/// the cell's alone, though the next one stands nearer than a word.
#[cfg(feature = "html")]
#[test]
fn a_ruled_tables_lines_are_no_formulas_bars() {
    let face = MathFace::committed();
    let cell = |formula: &Formula| {
        let math = math(formula, false);
        format!("<td style=\"border: 1px solid\">{math}</td>")
    };
    let rows: String = STACKED
        .chunks(2)
        .map(|row| format!("<tr>{}</tr>", row.iter().map(cell).collect::<String>()))
        .collect();
    let document = laid_out(
        Some(&face),
        &format!("<table style=\"border-collapse: collapse\">{rows}</table>"),
    );
    assert!(document.page(0).expect("a page").table_rules().rules.len() > 20);
    let mut found = 0;
    for (index, known) in (0..).zip(known(&document)) {
        let text = document.page(index).expect("a page").text();
        let zones = hidden(&document, index);
        let zones: Vec<String> = zones.iter().map(|zone| read(&text, &zone.chars)).collect();
        let known: Vec<String> = known
            .iter()
            .map(|known| read(&text, &known.chars))
            .collect();
        assert_eq!(zones, known, "page {index}");
        found += known.len();
    }
    assert_eq!(found, STACKED.len());
}

/// A stream of `bytes`, its dictionary holding `entries` too.
fn stream(entries: &str, bytes: &[u8]) -> Vec<u8> {
    let mut object = format!("<< {entries} /Length {} >>\nstream\n", bytes.len()).into_bytes();
    object.extend_from_slice(bytes);
    object.extend_from_slice(b"\nendstream");
    object
}

/// The file of `objects`, numbered from 1, the first of them its catalogue.
fn file(objects: &[Vec<u8>]) -> Document {
    let mut file = b"%PDF-2.0\n".to_vec();
    let mut offsets = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        offsets.push(file.len());
        file.extend_from_slice(format!("{} 0 obj\n", at + 1).as_bytes());
        file.extend_from_slice(object);
        file.extend_from_slice(b"\nendobj\n");
    }
    let (start, size) = (file.len(), objects.len() + 1);
    file.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        file.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    file.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n").as_bytes(),
    );
    Document::open(file).expect("the file opens")
}

/// A file of the committed face, whole, as `/M`, with `content` on a page and
/// Times-Roman as `/R`: a subset this engine writes has no `MATH` table. The code
/// `(!)` is an arrow in it, and what Symbol lengthens one with in `/S`.
fn whole_face(content: &str) -> Document {
    let face = MathFace::committed();
    let width = |code: u8| match char::from(code) {
        '!' => face.glyph('\u{2192}').advance,
        c if content.contains(c) => face.glyph(c).advance,
        _ => 0.0,
    };
    let widths: Vec<String> = (32..127).map(|code| width(code).to_string()).collect();
    file(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
          /Resources << /Font << /R 5 0 R /M 6 0 R /S 9 0 R >> >> >>"
            .to_vec(),
        stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /Mathematics /FirstChar 32 /LastChar 126 \
             /Widths [{}] /Encoding << /BaseEncoding /WinAnsiEncoding \
             /Differences [33 /arrowright] >> /FontDescriptor 7 0 R >>",
            widths.join(" ")
        )
        .into_bytes(),
        b"<< /Type /FontDescriptor /FontName /Mathematics /Flags 32 /FontBBox [0 0 1000 1000] \
          /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 /FontFile2 8 0 R >>"
            .to_vec(),
        stream(&format!("/Length1 {}", face.sfnt.len()), &face.sfnt),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Symbol \
          /Encoding << /Differences [33 /arrowhorizex] >> >>"
            .to_vec(),
    ])
}

/// A face that carries a `MATH` table is one mathematics is set in, whatever
/// is written in it: `x = 1 + 2` is a formula there and a sentence beside it.
/// A face the page sets its words in is a text face, table or none.
#[test]
fn a_face_with_a_mathematics_table_sets_formulas() {
    let read_in = |content: &str| {
        let document = whole_face(content);
        let text = document.page(0).expect("a page").text();
        hidden(&document, 0)
            .iter()
            .map(|zone| read(&text, &zone.chars))
            .collect::<Vec<String>>()
    };
    let line = |font: &str, y: u32, text: &str| {
        format!("BT /{font} 12 Tf 1 0 0 1 72 {y} Tm ({text}) Tj ET ")
    };
    let both = line("M", 700, "x = 1 + 2") + &line("R", 650, "x = 1 + 2");
    assert_eq!(read_in(&both), ["x=1+2"]);
    let words = line("M", 700, "a page of words and x = 1 + 2");
    assert_eq!(read_in(&words), Vec::<String>::new());
}

/// An arrow drawn in parts of two faces, one the file embeds and a standard one
/// that it names alone, is one over the letters it is as long as.
#[test]
fn an_arrow_two_faces_draw_is_one_over_its_letters() {
    let show = |font: &str, size: f64, x: f64, y: f64, text: &str| {
        format!("BT /{font} {size} Tf 1 0 0 1 {x} {y} Tm ({text}) Tj ET ")
    };
    let face = MathFace::committed();
    let row = "A + B";
    let advances = row.chars().map(|c| face.glyph(c).advance * 0.012);
    let part = advances.sum::<f64>() / 2.0;
    let content = show("M", 12.0, 100.0, 700.0, row)
        + "/Span << /ActualText <FEFF2192> >> BDC "
        + &show("S", part, 100.0, 706.0, "!")
        + &show("M", part, 100.0 + part, 706.0, "!")
        + "EMC";
    let document = whole_face(&content);
    let trees: Vec<Option<String>> = hidden(&document, 0)
        .iter()
        .map(|zone| zone.mathml().and_then(|tree| canonical(&tree)))
        .collect();
    let expected = "<math display=\"block\"><mover accent=\"true\"><mrow>\
                    <mi mathvariant=\"normal\">A</mi><mo>+</mo><mi mathvariant=\"normal\">B</mi></mrow>\
                    <mo>→</mo></mover></math>";
    assert_eq!(trees, [Some(expected.to_owned())]);
}

/// A formula the structure tree states is answered from it, in the page's
/// order among the ones read from the page, and one with nothing to say it is
/// mathematics but the tree is answered from the tree alone.
#[cfg(feature = "html")]
#[test]
fn a_stated_formula_is_answered_from_the_tree() {
    // An upright letter, in a face that says nothing of what it sets: a build
    // that carries a mathematics face has characters of its own for the others.
    let plain = "<mi mathvariant=\"normal\">x</mi><mo>=</mo><mn>1</mn><mo>+</mo><mn>2</mn>";
    let telling = "<mi mathvariant=\"normal\">x</mi><mo>≤</mo><mn>1</mn>";
    let math = |inside: &str, display: &str| {
        format!("<math display=\"{display}\" style=\"font-family: serif\">{inside}</math>")
    };
    let document = laid_out(
        None,
        &format!(
            "<p>Let {} hold.</p>{}<p>And y ≥ 3.</p>{}",
            math(plain, "inline"),
            math(telling, "block"),
            math(plain, "block"),
        ),
    );
    let page = document.page(0).expect("a page");
    let text = page.text();
    let tell = |options: &MathOptions| -> Vec<(MathSource, bool, String)> {
        page.math(options)
            .iter()
            .map(|zone| (zone.source, zone.display, read(&text, &zone.chars)))
            .collect()
    };
    let (stated, inferred) = (MathSource::Stated, MathSource::Inferred);
    assert_eq!(
        tell(&MathOptions::default()),
        [
            (stated, false, "x=1+2".to_owned()),
            (stated, true, "x≤1".to_owned()),
            (inferred, false, "y≥3".to_owned()),
            (stated, true, "x=1+2".to_owned()),
        ]
    );
    let hide = MathOptions {
        hide_structure: true,
    };
    assert_eq!(
        tell(&hide),
        [
            (inferred, true, "x≤1".to_owned()),
            (inferred, false, "y≥3".to_owned()),
        ]
    );
}

/// The trees a page's structure states, as the markup they are.
fn stated_trees(document: &Document, index: u32) -> Vec<String> {
    const START: &str = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"";
    let page = document.page(index).expect("a page");
    page.math(&MathOptions::default())
        .iter()
        .filter(|zone| zone.source == MathSource::Stated)
        .map(|zone| {
            assert_eq!(zone.warnings, []);
            let markup = zone.mathml().expect("a stated tree");
            let rest = markup.strip_prefix(START).expect("in its namespace");
            format!("<math{rest}")
        })
        .collect()
}

/// What the structure states is answered as it stands: with the elements that
/// draw nothing and the attributes that do not show, and a formula inside
/// another as text of the token that holds it.
#[cfg(feature = "html")]
#[test]
fn a_stated_tree_is_the_markup_the_structure_holds() {
    let whole = "<math alttext=\"a sum\" display=\"block\"><mfrac linethickness=\"0\">\
                 <mi mathvariant=\"bold\">v</mi><mi mathvariant=\"normal\">x</mi></mfrac>\
                 <mspace width=\"1em\"/><mi>f</mi><mo>\u{2061}</mo><msqrt><mfenced><mi>a</mi>\
                 <mi>b</mi></mfenced></msqrt><mo>&lt;</mo><mtext>any &amp; all</mtext></math>";
    let inner = "<math><mi>y</mi><mo>≥</mo><mn>0</mn></math>";
    let outer = |inner: &str| format!("<math><mi>x</mi><mtext>where {inner}</mtext></math>");
    let document = laid_out(None, &format!("{whole}<p>Let {} hold.</p>", outer(inner)));
    assert_eq!(stated_trees(&document, 0), [whole.to_owned(), outer("y≥0")]);
}

/// A formula two pages draw is read on each as what that page draws of it, and
/// an element that is not MathML's groups what it holds.
#[test]
fn a_formula_over_two_pages_is_read_on_each() {
    let page = |content: u32, parents: u32| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {content} 0 R \
             /StructParents {parents} /Resources << /Font << /R 7 0 R >> >> >>"
        )
        .into_bytes()
    };
    let text = |shown: [&str; 2]| {
        let [first, second] = shown;
        let content = format!(
            "BT /R 12 Tf 72 700 Td /mi << /MCID 0 >> BDC ({first}) Tj EMC \
             /mo << /MCID 1 >> BDC ({second}) Tj EMC ET"
        );
        stream("", content.as_bytes())
    };
    let element = |entries: &str| format!("<< /Type /StructElem {entries} >>").into_bytes();
    let mathml = |name: &str, entries: &str| element(&format!("/S /{name} /NS 11 0 R {entries}"));
    let document = file(&[
        b"<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 8 0 R >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(5, 0),
        page(6, 1),
        text(["x", "="]),
        text(["y", "!"]),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        b"<< /Type /StructTreeRoot /K 9 0 R /ParentTree 17 0 R /Namespaces [11 0 R] >>".to_vec(),
        element("/S /Formula /P 8 0 R /K 10 0 R"),
        mathml("math", "/P 9 0 R /K [12 0 R 13 0 R 14 0 R]"),
        b"<< /Type /Namespace /NS (http://www.w3.org/1998/Math/MathML) >>".to_vec(),
        mathml("mi", "/P 10 0 R /Pg 3 0 R /K 0"),
        mathml("mo", "/P 10 0 R /Pg 3 0 R /K 1"),
        element("/S /Span /P 10 0 R /Pg 4 0 R /K [15 0 R 16 0 R]"),
        mathml("mi", "/P 14 0 R /Pg 4 0 R /K 0"),
        mathml("mo", "/P 14 0 R /Pg 4 0 R /K 1"),
        b"<< /Nums [0 [12 0 R 13 0 R] 1 [15 0 R 16 0 R]] >>".to_vec(),
    ]);
    assert_eq!(
        stated_trees(&document, 0),
        ["<math><mi>x</mi><mo>=</mo></math>"]
    );
    assert_eq!(
        stated_trees(&document, 1),
        ["<math><mrow><mi>y</mi><mo>!</mo></mrow></math>"]
    );
}

/// A structure element of the page of [`tagged`].
fn element(kind: &str, kids: &str, entries: &str) -> String {
    format!("<< /Type /StructElem /S /{kind} /Pg 3 0 R /K [{kids}] {entries} >>")
}

/// One of MathML's.
fn mathml(kind: &str, kids: &str, entries: &str) -> String {
    element(kind, kids, &format!("/NS 7 0 R {entries}"))
}

/// A page that draws `content`, with a font `R`, and whose structure tree is `tree`.
fn tagged(content: &str, tree: &str) -> Document {
    file(&[
        b"<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 6 0 R >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
          /Resources << /Font << /R 5 0 R >> >> >>"
            .to_vec(),
        stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        format!("<< /Type /StructTreeRoot /K [{tree}] /Namespaces [7 0 R] >>").into_bytes(),
        b"<< /Type /Namespace /NS (http://www.w3.org/1998/Math/MathML) >>".to_vec(),
    ])
}

/// What stands beside the mathematics in a formula's element as a text of its
/// own, the number of an equation or its caption, is none of its characters, and
/// a formula in that text is one by itself. Whatever else stands there draws it.
#[test]
fn a_formulas_number_and_caption_are_none_of_its_characters() {
    let content = "BT /R 12 Tf 72 700 Td /mi << /MCID 0 >> BDC (x) Tj EMC \
                   /mo << /MCID 1 >> BDC (=) Tj EMC /Span << /MCID 2 >> BDC (1) Tj EMC \
                   100 0 Td /Lbl << /MCID 3 >> BDC (\\(7\\)) Tj EMC \
                   -100 -20 Td /Caption << /MCID 4 >> BDC (the value of ) Tj EMC \
                   /mi << /MCID 5 >> BDC (y) Tj EMC ET";
    let tokens = [
        mathml("mi", "0", ""),
        mathml("mo", "1", ""),
        mathml("mn", "", "/ActualText (1)"),
    ];
    let number = element("Lbl", "3", "");
    let inner = mathml("math", &mathml("mi", "5", ""), "");
    let inner = element("Formula", &inner, "");
    let kids = [
        mathml("math", &tokens.concat(), ""),
        element("Span", &format!("2 {number}"), ""),
        element("Caption", &format!("4 {inner}"), ""),
    ];
    let tree = element("Formula", &kids.concat(), "");
    let document = tagged(content, &tree);
    assert_eq!(
        stated_trees(&document, 0),
        [
            "<math><mi>x</mi><mo>=</mo><mn>1</mn></math>",
            "<math><mi>y</mi></math>"
        ]
    );
    let page = document.page(0).expect("a page");
    let (zones, text) = (page.math(&MathOptions::default()), page.text());
    let drawn: Vec<String> = zones.iter().map(|zone| read(&text, &zone.chars)).collect();
    assert_eq!(drawn, ["x=1", "y"]);
    let (_, _, right, _) = zones[0].quad.bounds();
    assert!(right < 172.0, "its number is drawn at 172, not {right}");
}

/// The names of a formula's elements and attributes are the file's to state, and what
/// is written with them stands in markup that knows more names than MathML's: one
/// that MathML does not have groups what it holds, and an attribute that is not of the
/// formula is left out, in the MathML and in the Markdown that has it.
#[test]
fn a_stated_formula_has_the_names_of_mathml_alone() {
    let content = "BT /R 12 Tf 72 700 Td /mi << /MCID 0 >> BDC (x) Tj EMC \
                   /mo << /MCID 1 >> BDC (=) Tj EMC /mn << /MCID 2 >> BDC (1) Tj EMC \
                   /script << /MCID 3 >> BDC (alert\\(2\\)) Tj EMC ET";
    let owned = |entries: &str| format!("/A << /O /NSO /NS 7 0 R {entries} >>");
    let handler = owned("/onclick (alert\\(1\\)) /mathvariant (normal) /style (position:fixed)");
    let going = owned("/href (javascript:alert\\(1\\)) /encoding (text/html) /onload (go\\(\\))");
    let picture = mathml("img", "", &owned("/src (x) /onerror (alert\\(1\\))"));
    let kids = [
        mathml("mi", "0", &handler),
        mathml(
            "annotation-xml",
            &format!("{} {picture}", mathml("svg", "1", "")),
            &going,
        ),
        mathml(
            "msup",
            &format!("{} {}", mathml("mn", "2", ""), mathml("script", "3", "")),
            "",
        ),
    ];
    let formula = element(
        "Formula",
        &mathml("math", &kids.concat(), &owned("/tabindex 1")),
        "",
    );
    let document = tagged(content, &formula);
    assert_eq!(
        stated_trees(&document, 0),
        [
            "<math><mi mathvariant=\"normal\">x</mi><annotation-xml encoding=\"text/html\">\
          <mrow><mtext>=</mtext></mrow><mrow/></annotation-xml>\
          <msup><mn>1</mn><mrow><mtext>alert(2)</mtext></mrow></msup></math>"
        ]
    );
    let export = document.export(&tinker_pdf::export::ExportOptions::default());
    let markdown = export.markdown();
    assert!(markdown.contains("<math"), "{markdown}");
    for named in [
        "<script", "<img", "<svg", "onclick", "onerror", "onload", "href", "style",
    ] {
        assert!(!markdown.contains(named), "{named}: {markdown}");
    }
}

/// A sign that lines draw, and no glyph, says what its sequence's property list
/// states of it, once however often it is claimed; a glyph that has a stated text
/// says that text and no more.
#[test]
fn a_sign_drawn_by_lines_says_what_its_sequence_states() {
    let content = "BT /R 12 Tf 72 700 Td /mi << /MCID 0 >> BDC (x) Tj EMC ET \
                   /mo << /MCID 1 /ActualText (=) >> BDC 80 702 6 .5 re 80 705 6 .5 re f EMC \
                   BT /R 12 Tf 90 700 Td /mn << /MCID 2 >> BDC (1) Tj EMC \
                   /mo << /MCID 3 /ActualText <FEFF2264> >> BDC (!) Tj EMC \
                   /mi << /MCID 4 >> BDC (y) Tj EMC ET";
    let tokens = [
        mathml("mi", "0", ""),
        mathml("mo", "1 1", ""),
        mathml("mn", "2", ""),
        mathml("mo", "3 1", ""),
        mathml("mi", "4", ""),
    ];
    let formula = element("Formula", &mathml("math", &tokens.concat(), ""), "");
    let document = tagged(content, &formula);
    assert_eq!(
        stated_trees(&document, 0),
        ["<math><mi>x</mi><mo>=</mo><mn>1</mn><mo>≤</mo><mi>y</mi></math>"]
    );
}

/// Glyphs heaped on one another are not compared for ever: the page's
/// mathematics is one zone that is not read. And a page of more rules than
/// are read says that a formula on it may want a bar.
#[test]
fn a_page_past_its_bounds_says_so() {
    let mut heap = String::from("BT /S 12 Tf ");
    for _ in 0..20_000 {
        heap += "1 0 0 1 300 400 Tm (!) Tj ";
    }
    heap += "ET";
    let zones = hidden(&drawn(&heap), 0);
    assert_eq!(zones.len(), 1);
    assert_eq!(
        zones[0].warnings,
        [MathWarning::ZoneTooLarge { glyphs: 20_000 }]
    );

    // So are delimiters in one another, which all may enclose a matrix.
    let deep = 1300;
    let nested = |c: char, from: f64| {
        let one = |at: usize| format!("1 0 0 1 {} 395.5 Tm (\\{c}) Tj ", from + 0.1 * at as f64);
        (0..deep).map(one).collect::<String>()
    };
    let (open, close) = (nested('(', 20.0), nested(')', 180.0));
    let nested = format!(
        "BT /R 28.14 Tf {open}{close}/I 10 Tf 1 0 0 1 160 406 Tm (a) Tj 1 0 0 1 160 394 Tm (b) Tj \
         /S 10 Tf 1 0 0 1 320 400 Tm (!) Tj /I 10 Tf 1 0 0 1 330 400 Tm (y) Tj ET"
    );
    let zones = hidden(&drawn(&nested), 0);
    assert_eq!(zones.len(), 1);
    let glyphs = 2 * deep + 4;
    assert_eq!(zones[0].warnings, [MathWarning::ZoneTooLarge { glyphs }]);
    assert_eq!(zones[0].chars.len(), glyphs);

    let rules = tinker_pdf::tables::MAX_TABLE_RULES + 1;
    let mut ruled =
        String::from("BT /I 12 Tf 72 700 Td (x) Tj /S 12 Tf (!) Tj /I 12 Tf (y) Tj ET ");
    for at in 0..rules {
        ruled += &format!("72 {} 9 0.5 re f ", 20 + at % 500);
    }
    let zones = hidden(&drawn(&ruled), 0);
    assert_eq!(zones.len(), 1);
    assert_eq!(zones[0].warnings, [MathWarning::RulesUnread { rules }]);
}
