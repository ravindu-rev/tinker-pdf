"""What a parity script of bindings/parity writes down, a line a value
(docs/design/bindings-write.md, "Parity scripts"). projected.py, which
`cargo xtask bindings-project` writes, has the scripts."""

import os
import pathlib

import projected
import tinker_pdf


class Shown:
    def __init__(self):
        self.lines = []

    def line(self, text):
        self.lines.append(text + "\n")

    @staticmethod
    def file(path):
        """A file of the checkout."""
        return pathlib.Path(os.environ["TINKER_PDF_ROOT"], path).read_bytes()

    def fails(self, run, letters):
        """A call that is refused: its sentence and its error."""
        try:
            run()
        except ValueError as refused:
            sentence = tinker_pdf.show_value(str(refused), "t")
            error = tinker_pdf.show_value(refused.error, letters)
            self.line(f"[{sentence}, {error}]")
            return
        raise AssertionError("a call the script says fails does not")

    def tries(self, run, answer, letters):
        """A call that may be refused: what it answers, or that.

        A live object is `answer`, the number of its type, and anything else
        what `answer` says it is.
        """
        try:
            own = run()
        except ValueError as refused:
            sentence = tinker_pdf.show_value(str(refused), "t")
            error = tinker_pdf.show_value(refused.error, letters)
            self.line(f"[{sentence}, {error}]")
            return
        if isinstance(answer, int):
            self.line(f"object {answer}")
        else:
            self.line(tinker_pdf.show_value(own, answer))

    # What a script asks of every harness.

    @staticmethod
    def given_open(data):
        return tinker_pdf.Document(data)

    @staticmethod
    def given_unlock(doc, password):
        try:
            doc.authenticate(password)
        except ValueError:
            return False
        return True

    @staticmethod
    def given_edit(doc):
        return doc.editor()

    @staticmethod
    def given_saved(editor):
        return editor.save()

    @staticmethod
    def given_build():
        return tinker_pdf.DocumentBuilder()

    @staticmethod
    def given_build20():
        return tinker_pdf.DocumentBuilder.with_version(2, 0)

    @staticmethod
    def given_begin(builder, width, height):
        return builder.begin_page(width, height)

    @staticmethod
    def given_push(builder, page):
        builder.push_page(page)

    @staticmethod
    def given_finish(builder):
        return builder.finish()

    @staticmethod
    def given_tag(kind):
        return tinker_pdf.Tag(kind)

    @staticmethod
    def given_opened(page, tag):
        page.open_tag(tag)

    @staticmethod
    def given_closed(page):
        page.close_tag()

    @staticmethod
    def given_trusting(certificate):
        anchors = tinker_pdf.TrustAnchors()
        anchors.add(certificate)
        return anchors


def run_all(to):
    """Runs every script, each into a file of its name in the directory `to`."""
    for name, script in projected.SCRIPTS.items():
        shown = Shown()
        script(shown)
        pathlib.Path(to, name + ".txt").write_bytes("".join(shown.lines).encode())
        print(f"SHOWN {name}")
