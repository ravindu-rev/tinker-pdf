package main

import (
	"fmt"
	"math"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	. "github.com/ravindu-rev/tinker-pdf/bindings/go"
)

// shown is what a parity script of bindings/parity has written down, a line a
// value, in the text form docs/design/bindings-write.md gives (Parity
// scripts).
//
// projected.go, which cargo xtask bindings-project writes, has the scripts. A
// record is the engine's own to write; everything else is written here from
// what the package handed back, so a value the package reads wrongly is
// written wrongly.
type shown struct {
	text strings.Builder
}

func (s *shown) line(text string) {
	s.text.WriteString(text)
	s.text.WriteByte('\n')
}

// fails is a call that is refused: its sentence and its error.
func (s *shown) fails(run func() error, text func(any) string) {
	refused, ok := run().(*Error)
	if !ok || refused.Value == nil {
		panic("a call the script says fails does not")
	}
	s.line(showParts(showText(refused.Message), text(refused.Value)))
}

// tries is a call that may be refused: what it answers, or that.
func (s *shown) tries(run func() (string, error), text func(any) string) {
	own, err := run()
	if err == nil {
		s.line(own)
		return
	}
	s.fails(func() error { return err }, text)
}

// What a script asks of every harness.

func givenOpen(data []byte) *Document { return got(Open(data)) }

func givenUnlock(doc *Document, password string) bool {
	_, err := doc.Authenticate(password)
	return err == nil
}

func givenEdit(doc *Document) *Editor { return got(doc.Editor()) }

func givenSaved(editor *Editor) []byte { return got(editor.Save(got(DefaultWriteOptions()))) }

func givenBuild() *Builder { return got(NewBuilder()) }

func givenBuild20() *Builder { return got(NewBuilderWithVersion(2, 0)) }

func givenBegin(builder *Builder, width, height float64) *PageBuilder {
	return got(builder.BeginPage(width, height))
}

func givenPush(builder *Builder, page *PageBuilder) { done(builder.PushPage(page)) }

func givenFinish(builder *Builder) []byte { return got(builder.Finish()) }

func givenTag(kind []byte) *Tag { return got(NewTag(kind)) }

func givenOpened(page *PageBuilder, tag *Tag) { done(page.OpenTag(tag)) }

func givenClosed(page *PageBuilder) { done(page.CloseTag()) }

func givenTrusting(certificate []byte) *TrustAnchors {
	anchors := NewTrustAnchors()
	done(anchors.Add(certificate))
	return anchors
}

// showAll runs every script, each into a file of its name in the directory
// to.
func showAll(to string) {
	for _, script := range projected {
		out := new(shown)
		script.run(out)
		done(os.WriteFile(filepath.Join(to, script.name+".txt"), []byte(out.text.String()), 0o644))
		fmt.Printf("SHOWN %s\n", script.name)
	}
}

// file is a file of the checkout.
func file(path string) []byte {
	return got(os.ReadFile(filepath.Join(os.Getenv("TINKER_PDF_ROOT"), filepath.FromSlash(path))))
}

// got is v, of a call that is to go right.
func got[T any](v T, err error) T {
	done(err)
	return v
}

func done(err error) {
	if err != nil {
		panic(err)
	}
}

func ptr[T any](v T) *T { return &v }

// with is v with what set does to it.
func with[T any](v T, set func(*T)) T {
	set(&v)
	return v
}

// What no literal of Go's is: a constant's zero has no sign.
var (
	nan          = math.NaN()
	inf          = math.Inf(1)
	negativeZero = math.Copysign(0, -1)
)

func showBool(v bool) string { return strconv.FormatBool(v) }

func showInt[T ~int8 | ~int16 | ~int32 | ~int64](v T) string { return strconv.FormatInt(int64(v), 10) }

func showUint[T ~uint8 | ~uint16 | ~uint32 | ~uint64](v T) string {
	return strconv.FormatUint(uint64(v), 10)
}

func showReal(v float64) string {
	if math.IsNaN(v) {
		return "nan"
	}
	return fmt.Sprintf("r%016x", math.Float64bits(v))
}

func showText(v string) string {
	var text strings.Builder
	text.WriteByte('"')
	for _, letter := range []byte(v) {
		if letter >= 0x20 && letter <= 0x7E && letter != '"' && letter != '\\' {
			text.WriteByte(letter)
		} else {
			fmt.Fprintf(&text, "\\x%02x", letter)
		}
	}
	text.WriteByte('"')
	return text.String()
}

func showBytes(v []byte) string {
	hash := uint64(0xcbf29ce484222325)
	for _, letter := range v {
		hash = (hash ^ uint64(letter)) * 0x100000001b3
	}
	return fmt.Sprintf("<%d:%016x>", len(v), hash)
}

func showOption[T any](v *T, text func(T) string) string {
	if v == nil {
		return "none"
	}
	return text(*v)
}

func showNilable[T any](v T, isNil bool, text func(T) string) string {
	if isNil {
		return "none"
	}
	return text(v)
}

func showList[T any](all []T, text func(T) string) string {
	parts := make([]string, len(all))
	for i, one := range all {
		parts[i] = text(one)
	}
	return showParts(parts...)
}

func showParts(all ...string) string { return "[" + strings.Join(all, ", ") + "]" }

func showArm(kind, arm int) string { return fmt.Sprintf("%d.%d", kind, arm) }

func showObject(kind int) string { return fmt.Sprintf("object %d", kind) }

func showResult[T, E any](v Result[T, E], right func(T) string, wrong func(E) string) string {
	if v.Err != nil {
		return "0.1{" + wrong(*v.Err) + "}"
	}
	return "0.0{" + right(*v.Ok) + "}"
}
