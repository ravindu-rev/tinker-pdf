# The package in a browser

Two pages that load the npm package from where it is built, and need nothing but a
server of files. They have no build step and ask no other server for anything.

| Page | What it is |
| --- | --- |
| `index.html` | draws the PDF it is handed, before and after it is handed a font |
| `playground.html` | examples of the package that are edited and run where they are read |

## Running them

The package's two builds first, then any server over the **root of the
repository**, since the examples open documents of its `testdata/`:

```bash
RUSTFLAGS="-C target-feature=+simd128" wasm-pack build --release --target web --out-dir pkg bindings/js
wasm-pack build --release --target web --out-dir pkg-plain bindings/js
node bindings/js/pack.mjs bindings/js/pkg bindings/js/pkg-plain
python -m http.server 8080
```

The pages are then `http://localhost:8080/bindings/js/demo/` and
`http://localhost:8080/bindings/js/demo/playground.html`. The second takes an
example's name after a `#`, as in `playground.html#fill-a-form`.

## The examples

Each file of `examples/` is one example, and a module as it would stand in a
project of one's own: it imports the package by its name. What it opens comes from
`load`, and what it makes goes to `print`, `draw` and `save`, which are the page's
(`playground/stage.mjs`) and not the package's. Its last lines say what it prints.

An example is added as a file there and a line in `playground/examples.mjs`, which
is the order the page lists them in.

What is typed is run as a module in the tab. A file that is handed to the page is
opened by its name, and nothing of it leaves the tab.

## Checking them

```bash
cd bindings/js/demo
npm install
node verify.mjs ../../../testdata/simple-text.pdf <face.ttf>
node verify-playground.mjs
```

Both open their page in a headless browser through Playwright. `verify.mjs` holds
`index.html` to drawing nothing without a font and a line of text with one.
`verify-playground.mjs` runs every example twice over one build, in Node and in the
page, and holds the page's text, the pixels of its canvases and the files it offers
to what came in Node, and the text to what the example says of itself. It also edits
an example, has one go wrong, brings one back, and hands the page a file.
`verify-playground.mjs` takes the folder of another build as its argument, and
`CHROMIUM` names a browser where Playwright has none of its own.
