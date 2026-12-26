"""Proves an installed wheel is the engine, not merely an importable module.

Run against a wheel that has been `pip install`ed, never against the source
tree:

    python bindings/python/tests/wheel_smoke.py testdata/simple-text.pdf FACE.ttf

The trap here is PRE-A's, one ecosystem out. `testdata/simple-text.pdf` names
Helvetica and embeds no font program, and this engine bundles no faces and
reads no font directories -- so a render of it returns a correctly sized,
entirely blank bitmap. Every assertion of the shape "a bitmap came back with
the right dimensions" passes on that, and it would pass equally on a wheel
whose renderer had been replaced with a memset.

So the render is asserted twice: **blank without a face, inked with one.**
The pair is what says the pixels came from the engine, and it exercises the
`set_fonts` seam at the same time -- which is the call a Python host must
make for any document that does not embed its fonts, and therefore the one
most worth proving crosses the binding.

The script prints `WHEEL-SMOKE: RAN` on success. CI greps for that, because a
Python script that imports nothing and exits 0 looks exactly like a passing
one.
"""

import gc
import pathlib
import sys
import tempfile
import threading
import weakref

import tinker_pdf


"""One face per platform the release matrix builds on.

`auto` resolves through this list. It is a list rather than a fallback to
"render without a face" on purpose: a missing face would otherwise turn the
inked half of this test into a skip, and a skip exits 0 and reads exactly like
a pass -- the failure mode every RAN / SKIPPED banner in this repository is
written to avoid.
"""
FACES = [
    # windows-latest
    "C:/Windows/Fonts/arial.ttf",
    # macos runners
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/Library/Fonts/Arial.ttf",
    # ubuntu-latest, after `apt-get install fonts-dejavu-core`
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu/DejaVuSans.ttf",
]


def resolve_face(argument):
    if argument != "auto":
        return pathlib.Path(argument)
    for candidate in FACES:
        path = pathlib.Path(candidate)
        if path.is_file():
            return path
    raise SystemExit(
        "no font face found. This test needs one: the engine bundles no faces, "
        "so without one the inked half cannot run, and a version of it that "
        "quietly skipped would pass on a wheel that renders nothing at all.\n"
        "Looked in:\n  " + "\n  ".join(FACES)
    )


def ink(bitmap):
    """Pixels whose first channel is not the white background."""
    pixels = bitmap.data
    return sum(1 for i in range(0, len(pixels), bitmap.components) if pixels[i] != 0xFF)


def pdf(bodies):
    """A PDF of `bodies`, numbered from 1, the first its catalog, with a
    classic cross-reference table."""
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, body in enumerate(bodies, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % number + body + b"\nendobj\n"
    table = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(bodies) + 1)
    for offset in offsets:
        out += b"%010d 00000 n \n" % offset
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (
        len(bodies) + 1,
        table,
    )
    return bytes(out)


def heavy(pages, size):
    """`pages` pages of a line of Helvetica text and about `size` bytes of
    drawing each: few objects and many bytes, as a scan or a drawing is."""
    font = 3 + 2 * pages
    kids = b" ".join(b"%d 0 R" % (3 + 2 * at) for at in range(pages))
    bodies = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count %d /Kids [%s] >>" % (pages, kids),
    ]
    drawing = b"0 0 1 1 re f\n" * (size // 13)
    for at in range(pages):
        bodies.append(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]"
            b" /Resources << /Font << /F1 %d 0 R >> >> /Contents %d 0 R >>" % (font, 4 + 2 * at)
        )
        content = b"BT /F1 12 Tf 10 50 Td (page %d on demand) Tj ET\n" % (at + 1) + drawing
        bodies.append(b"<< /Length %d >>\nstream\n" % len(content) + content + b"\nendstream")
    bodies.append(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    return pdf(bodies)


def damaged():
    """A catalog and an empty tree whose table's second entry points into the
    first object, which an open of the bytes patches."""
    data = bytearray(pdf([b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Count 0 /Kids [] >>"]))
    entry = data.index(b"xref\n0 3\n") + 9 + 2 * 20
    data[entry : entry + 10] = b"0000000004"
    return bytes(data)


def updated():
    """Three pages saved linearized, then a title appended as an update, which
    leaves the length the linearization states behind."""
    linearized = tinker_pdf.Document(heavy(3, 0)).editor().save(mode="rewrite", linearize=True)
    editor = tinker_pdf.Document(linearized).editor()
    editor.set_title("updated")
    return editor.save(mode="incremental")


def warned(document):
    return [(w.kind, w.offset, w.object) for w in document.warnings()]


def on_demand():
    """`Document.open(path)` reads on demand by the rule: a file whose bytes
    open the same streamed stays streamed and answers as its bytes do, and a
    damaged file and a linearized one updated since are read whole and warn
    what their bytes warn."""
    with tempfile.TemporaryDirectory() as directory:
        data = heavy(4, 1 << 20)
        path = pathlib.Path(directory) / "heavy.pdf"
        path.write_bytes(data)
        by_path = tinker_pdf.Document.open(str(path))
        by_bytes = tinker_pdf.Document(data)
        assert by_path.page_count == by_bytes.page_count == 4, (by_path.page_count, by_bytes.page_count)
        assert by_path.page_text(0) == by_bytes.page_text(0), (by_path.page_text(0), by_bytes.page_text(0))
        assert "page 1 on demand" in by_path.page_text(0), by_path.page_text(0)
        assert by_path.is_streamed, "a file its bytes answer for stays on demand"
        assert not by_bytes.is_streamed
        print(f"on demand: {len(data)} bytes, {by_path.page_count} pages, streamed")
        for name, data in [("damaged", damaged()), ("updated", updated())]:
            path = pathlib.Path(directory) / f"{name}.pdf"
            path.write_bytes(data)
            by_path = tinker_pdf.Document.open(str(path))
            by_bytes = tinker_pdf.Document(data)
            assert warned(by_path) == warned(by_bytes), (name, warned(by_path), warned(by_bytes))
            assert not by_path.is_streamed, f"{name}: read whole"
            print(f"{name}: read whole, {len(warned(by_path))} warnings, as its bytes")
        del by_path, by_bytes


class Memory:
    """A source over bytes in hand, which can be told to withhold them."""

    def __init__(self, data, withhold=False):
        self.data = data
        self.withhold = withhold
        self.reads = 0

    def __len__(self):
        return len(self.data)

    def read(self, offset, size):
        self.reads += 1
        return None if self.withhold else self.data[offset : offset + size]


def own_source():
    """`ByteSource.of(source)` reads a document of a source Python implements:
    behind one that counts what is asked of it, from several threads at once,
    and a range it has not named by the error."""
    data = heavy(4, 1 << 16)
    memory = Memory(data)
    counting = tinker_pdf.CountingSource.new(tinker_pdf.ByteSource.of(memory))
    streamed = tinker_pdf.Document.open_streaming(counting.as_byte_source())
    whole = tinker_pdf.Document(data)
    assert streamed.is_streamed

    # Each thread reads what the others are reading, by calls of both halves:
    # one that kept the interpreter's lock while it waited for another's read
    # would never end.
    found = []

    def read():
        texts = [streamed.page_text(at) for at in range(streamed.page_count)]
        found.append((texts, len(streamed.pages()), len(streamed.shared_cos().revisions())))

    threads = [threading.Thread(target=read, daemon=True) for _ in range(8)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(60)
        assert not thread.is_alive(), "a read waits for a lock another call keeps"
    texts = [whole.page_text(at) for at in range(4)]
    assert found == [(texts, 4, 1)] * 8, found
    assert memory.reads > 0 and counting.bytes_read() > 0

    withheld = tinker_pdf.ByteSource.of(Memory(data, withhold=True))
    try:
        tinker_pdf.Document.open_streaming(withheld)
    except ValueError as refused:
        assert refused.error.kind == "source_unavailable", refused.error
    else:
        raise AssertionError("a source that has none of the bytes opens nothing")
    try:
        tinker_pdf.ByteSource.of(object())
    except TypeError:
        pass
    else:
        raise AssertionError("an object without a length is no source")
    print(f"own source: {memory.reads} reads, 8 threads")


def operations(pdf):
    """An operation of an editor's journal ends where its `with` block does, by
    an exception too, which comes out of it: one entry either way, which `undo`
    takes back whole."""
    editor = tinker_pdf.Document(pdf).editor()
    editor.keep_journal()
    with editor.begin_operation("two entries"):
        editor.set_entry("/Root/Ours", tinker_pdf.PdfObject("int", value=1))
        editor.set_entry("/Root/Yours", tinker_pdf.PdfObject("int", value=2))
    try:
        with editor.begin_operation("one entry"):
            editor.set_entry("/Root/Ours", tinker_pdf.PdfObject("int", value=3))
            raise LookupError("stopped")
    except LookupError as raised:
        assert str(raised) == "stopped", raised
    else:
        raise AssertionError("what the block raises comes out of it")
    with editor.begin_operation("ended inside") as open_operation:
        open_operation.end()
    editor.set_entry("/Root/Ours", tinker_pdf.PdfObject("int", value=4))
    taken = [editor.undo(), editor.undo(), editor.undo()]
    assert taken == ["set_entry", "one entry", "two entries"], taken


def host_functions(pdf):
    """A function handed to a call runs where the facade runs it, on its worker
    threads too, and what it raises comes out of the call, which calls it no
    more. An answer that is of another kind is refused."""
    document = tinker_pdf.Document(pdf)
    threads = tinker_pdf.Parallelism("threads", value=2)
    kept = []

    def work(index, page):
        return index * 10 + (5 if page is None else page.index())

    document.walk_pages([2, 0, 9, 1], threads, work, lambda *own: kept.append(own))
    assert kept == [(2, 22), (0, 0), (9, 95), (1, 11)], kept

    calls = []

    def refuses(index, bitmap):
        calls.append(index)
        raise LookupError(f"not page {index}")

    options = tinker_pdf.RenderOptions(scale=0.1)
    try:
        document.render_pages([0, 1, 2], options, refuses)
    except LookupError as raised:
        assert str(raised) == "not page 0", raised
    else:
        raise AssertionError("what a function raises comes out of the call")
    assert calls == [0], calls

    try:
        document.walk_pages([0], threads, lambda *_: "text", lambda *_: None)
    except ValueError as refused:
        assert "work" in str(refused), refused
    else:
        raise AssertionError("an answer of another kind is refused")
    # What hands out one page after another is gone over by a loop, once.
    tables = document.tables((0, 3), tinker_pdf.TableOptions())
    assert [page.index for page in tables] == [0, 1, 2]
    assert list(tables) == []
    print("host functions: called in order, and what they raise comes out")


def kept_functions(picture):
    """A function the engine keeps is asked after the call that took it, has
    answered nothing where it raises, and is let go of with the last that has
    it."""
    asked, raised = [], []

    def fetch(name):
        asked.append((name.kind, name.value))
        if name.value == "broken.png":
            raise LookupError("no such file")
        return picture if name.value == "one.png" else None

    there = weakref.ref(fetch)
    files = tinker_pdf.HostResources.new(tinker_pdf.ResourceProvider.of(fetch))
    del fetch
    names = ("one.png", "broken.png", "none.png")
    markup = "".join(f'<img src="{name}" alt="">' for name in names).encode()
    hook = sys.unraisablehook
    sys.unraisablehook = lambda shown: raised.append(shown.exc_type)
    try:
        page = tinker_pdf.PageBox.new(240, 200)
        builder, _ = tinker_pdf.DocumentBuilder.from_html_with(markup, "", page, files)
    finally:
        sys.unraisablehook = hook
    assert asked == [("beside", name) for name in names], asked
    assert raised == [LookupError], raised
    tally = files.tally()
    assert (tally.answered, tally.unanswered) == (1, 2), tally
    gc.collect()
    assert there() is not None, "the resources have it"
    del builder, files
    gc.collect()
    assert there() is None, "nothing has it any more"
    print("kept functions: asked after the call, and let go of with the last that has them")


def changed_and_used_up(form):
    """A value is changed by a copy of it, one an enum has a default for is that
    where nothing is said, and an editor that a value took is refused by its
    name in both halves."""
    square = tinker_pdf.Annotation.square((20, 20, 80, 60))
    note = square._replace(contents="Here")
    assert (note.contents, square.contents, note.rect) == ("Here", None, square.rect), note
    assert tinker_pdf.PaletteChoice() == tinker_pdf.PaletteChoice("default")

    row = tinker_pdf.FormTable.from_csv("name\nAda\n").row(0)
    filled = tinker_pdf.form_batch.fill(tinker_pdf.Document(form), row)
    editor = filled.editor
    pages = editor.page_count
    joined = tinker_pdf.form_batch.join([filled], tinker_pdf.MergeOptions())
    assert joined.editor.page_count == pages, joined
    for call in (lambda: editor.page_count, lambda: editor.delete_page(0), editor.catalog):
        try:
            call()
        except ValueError as refused:
            assert "consumed" in str(refused), refused
        else:
            raise AssertionError("an editor that is used up answers no call")
    print("values: changed by a copy, made with nothing said, and used up once")


def main(pdf_path, face_path):
    pdf = pathlib.Path(pdf_path).read_bytes()
    face_file = resolve_face(face_path)
    face = face_file.read_bytes()
    print(f"face {face_file}")

    print(
        f"interpreter {sys.version_info.major}.{sys.version_info.minor}, "
        f"tinker_pdf {tinker_pdf.__version__}"
    )

    document = tinker_pdf.Document(pdf)
    print(
        f"pages={document.page_count} encrypted={document.is_encrypted} "
        f"size={document.page_size(0)}"
    )
    assert document.page_count == 3, document.page_count
    assert not document.is_encrypted

    text = document.page_text(0)
    assert "Tinker fixture" in text, text
    print(f"text={text.strip()[:40]!r}")

    bare = document.render(0, dpi=72.0)
    assert ink(bare) == 0, (
        "this fixture embeds no font program, so a build that bundles no faces "
        "must draw nothing -- if it drew something, this test is measuring the "
        "wrong thing"
    )

    document.set_fonts(face)
    drawn = document.render(0, dpi=72.0)
    painted = ink(drawn)
    print(
        f"bitmap {drawn.width}x{drawn.height} stride={drawn.stride} "
        f"comps={drawn.components} bytes={len(drawn.data)} ink={painted}"
    )
    assert painted > 100, f"only {painted} pixels of ink with a face supplied"
    assert len(drawn.data) == drawn.stride * drawn.height, "the pixel buffer is the wrong size"

    # The buffer protocol plan 13 names, which is how numpy and Pillow ingest
    # pixels without a copy.
    view = memoryview(drawn.data)
    assert view.nbytes == len(drawn.data)

    # The host's system fonts, over one root: the face this script was handed.
    # A root may be a font file, which the provider reads whatever its name, so
    # nothing else of the machine's is read.
    hosted = tinker_pdf.Document(pdf)
    assert ink(hosted.render(0, dpi=72.0)) == 0, "no provider yet, so nothing drawn"
    hosted.use_system_fonts([str(face_file)])
    painted = ink(hosted.render(0, dpi=72.0))
    assert painted > 100, f"only {painted} pixels of ink through the system-font provider"

    on_demand()
    own_source()
    host_functions(pdf)
    operations(pdf)
    fixtures = pathlib.Path(pdf_path).parent
    kept_functions((fixtures / "formats" / "picture.png").read_bytes())
    changed_and_used_up((fixtures / "form-fields.pdf").read_bytes())

    print("WHEEL-SMOKE: RAN, rendered, inked and opened on demand")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        print(__doc__)
        raise SystemExit(2)
    main(sys.argv[1], sys.argv[2])
