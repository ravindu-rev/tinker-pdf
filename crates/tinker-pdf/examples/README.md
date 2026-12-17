# Examples

One program per thing this engine is for. Each runs with **no
arguments** — it resolves a committed fixture through `CARGO_MANIFEST_DIR`, so
it works from any directory — and each takes an optional path to run against
something of your own:

```sh
cargo run -p tinker-pdf --example open
cargo run -p tinker-pdf --example open -- some-file.pdf
```

| Example | What it shows |
| --- | --- |
| `open` | opening a document and reading what the reader had to repair |
| `render` | a page to pixels, and the warnings that came with them |
| `extract` | text with its positions, not just its characters |
| `edit` | rotating and cropping a page, saved incrementally |
| `create` | a document built from nothing |
| `convert` | an EPUB, XPS or comic archive read as a document |
| `parallel` | every page rendered on threads the *caller* owns, checked against the serial render |
| `small_text` | the Liberation faces at 8 to 16 pixels, hinted and not, antialiased and monochrome, as PNGs to judge small text by |

They are ordinary cargo examples, so CI's `cargo test --workspace` compiles
them on every pull request, and the gates (`python3 -I tools/gates.py`) run
every one of them and check its output. An example
that compiles and does nothing is the same green tick as one that works, which
is the hazard [verification.md](../../../docs/verification.md) names.
