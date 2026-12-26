package tinkerpdf

/*
#include <stdlib.h>
#include "tinker_pdf.h"

// The Go functions in values_export.go.
TpdfValue *tinkerGoFunction(void *ctx, TpdfValue *args);
TpdfValue *tinkerGoKept(void *ctx, TpdfValue *args);
void tinkerGoLetGo(void *ctx);
*/
import "C"

import (
	"encoding/binary"
	"fmt"
	"math"
	"runtime/cgo"
	"strings"
	"sync"
	"unsafe"
)

// The facade's values over the C ABI: each crosses whole, in one block of
// bytes, and is read out of it into the types of the projected_ files or
// written into one from them.
//
// The block's form is the table of docs/design/bindings-write.md, Values.
// Nothing here knows a type: the projected_ files say what each is made of,
// and cargo xtask bindings-project writes them.

// Value is a value of the facade: a struct, or an arm of an enum that carries
// something.
type Value interface {
	write(w *blockWriter)
}

// ShowValue is the value as text, every byte of it specified and the same in
// every language: docs/design/bindings-write.md, Parity scripts.
func ShowValue(v Value) (string, error) {
	c := new(crossing)
	defer c.free()
	value := c.value(v.write)
	var out *C.char
	if err := c.run(func() C.enum_TpdfStatus { return C.tpdf_value_show(value, &out) }); err != nil {
		return "", err
	}
	return *takeString(out), nil
}

// Tuple2 is two parts of different types that stand together.
type Tuple2[A, B any] struct {
	V0 A
	V1 B
}

// Tuple3 is three parts that stand together.
type Tuple3[A, B, C any] struct {
	V0 A
	V1 B
	V2 C
}

// Tuple4 is four parts that stand together.
type Tuple4[A, B, C, D any] struct {
	V0 A
	V1 B
	V2 C
	V3 D
}

// Tuple5 is five parts that stand together.
type Tuple5[A, B, C, D, E any] struct {
	V0 A
	V1 B
	V2 C
	V3 D
	V4 E
}

// Tuple6 is six parts that stand together.
type Tuple6[A, B, C, D, E, F any] struct {
	V0 A
	V1 B
	V2 C
	V3 D
	V4 E
	V5 F
}

// Result is what went right or what went wrong, where a value holds either:
// one of the two is nil.
type Result[T, E any] struct {
	Ok  *T
	Err *E
}

// crossing holds what one call hands in, until it is over. Its first mistake
// stays, and the call is not made.
type crossing struct {
	err    error
	values []*C.TpdfValue
	texts  []*C.char
	hosts  []*hostCall
}

func (c *crossing) free() {
	for _, value := range c.values {
		C.tpdf_value_free(value)
	}
	for _, text := range c.texts {
		C.free(unsafe.Pointer(text))
	}
	for _, own := range c.hosts {
		own.handle.Delete()
		C.free(own.ctx)
	}
}

// run makes the call, if everything it hands in could be made.
func (c *crossing) run(f func() C.enum_TpdfStatus) error {
	if c.err != nil {
		return c.err
	}
	err := call(f)
	for _, own := range c.hosts {
		if own.panicked() {
			panic(own.why)
		}
	}
	return err
}

// hostCall is a function of the caller's as the engine calls one, on its worker
// threads too, for as long as the call it is handed to runs. No panic crosses
// into the engine: the first is kept, the function is not called again, and the
// call goes on with it when it is over.
type hostCall struct {
	handle cgo.Handle
	// Where C has the handle.
	ctx unsafe.Pointer
	// Reads what it is called with, and writes what it answers.
	run  func(*blockReader) func(*blockWriter)
	lock sync.Mutex
	// What it panicked with, which is nil for no panic: recover has none.
	why any
}

func (own *hostCall) panicked() bool {
	own.lock.Lock()
	defer own.lock.Unlock()
	return own.why != nil
}

func (own *hostCall) keep(why any) {
	own.lock.Lock()
	defer own.lock.Unlock()
	if own.why == nil {
		own.why = why
	}
}

// host is the context of a function of the caller's, which run is.
func (c *crossing) host(run func(*blockReader) func(*blockWriter)) unsafe.Pointer {
	own := &hostCall{run: run, ctx: C.malloc(C.size_t(unsafe.Sizeof(cgo.Handle(0))))}
	own.handle = cgo.NewHandle(own)
	*(*cgo.Handle)(own.ctx) = own.handle
	c.hosts = append(c.hosts, own)
	return own.ctx
}

func hostCallPointer() *[0]byte { return (*[0]byte)(C.tinkerGoFunction) }

func (own *hostCall) ran(args *C.TpdfValue) (answer *C.TpdfValue) {
	if own.panicked() {
		return nil
	}
	defer func() {
		if found := recover(); found != nil {
			own.keep(found)
			answer = nil
		}
	}()
	return ranWith(own.run, args)
}

// keptCall is the context of a function of the caller's that the engine keeps,
// which run is, and may call from any thread until it lets go of it. No panic
// crosses into the engine, and nobody is there to go on with one: a function
// that panics has answered nothing.
func keptCall(run func(*blockReader) func(*blockWriter)) unsafe.Pointer {
	ctx := C.malloc(C.size_t(unsafe.Sizeof(cgo.Handle(0))))
	*(*cgo.Handle)(ctx) = cgo.NewHandle(run)
	return ctx
}

func keptCallPointer() *[0]byte { return (*[0]byte)(C.tinkerGoKept) }

func keptFreePointer() *[0]byte { return (*[0]byte)(C.tinkerGoLetGo) }

func keptRan(ctx unsafe.Pointer, args *C.TpdfValue) (answer *C.TpdfValue) {
	defer func() {
		if recover() != nil {
			answer = nil
		}
	}()
	return ranWith((*(*cgo.Handle)(ctx)).Value().(func(*blockReader) func(*blockWriter)), args)
}

func keptLetGo(ctx unsafe.Pointer) {
	(*(*cgo.Handle)(ctx)).Delete()
	C.free(ctx)
}

// ranWith is what run answers to args, as the engine's own value.
func ranWith(run func(*blockReader) func(*blockWriter), args *C.TpdfValue) *C.TpdfValue {
	var buffer *C.TpdfBuffer
	err := call(func() C.enum_TpdfStatus { return C.tpdf_value_encode(args, &buffer) })
	if err != nil {
		panic(err)
	}
	write := run(&blockReader{block: takeBuffer(buffer), value: args})
	if write == nil {
		return nil
	}
	c := new(crossing)
	answer := c.value(write)
	if c.err != nil {
		c.free()
		panic(c.err)
	}
	return answer
}

// value is what write writes, as the engine's own value.
func (c *crossing) value(write func(*blockWriter)) *C.TpdfValue {
	w := new(blockWriter)
	write(w)
	if c.err == nil {
		c.err = w.err
	}
	var out *C.TpdfValue
	// The engine takes every object, whatever comes of the call.
	err := call(func() C.enum_TpdfStatus {
		data, length := bytesArg(w.block)
		var objects **C.TpdfValue
		if len(w.objects) > 0 {
			objects = &w.objects[0]
		}
		return C.tpdf_value_decode(data, length, objects, C.size_t(len(w.objects)), &out)
	})
	if err != nil {
		if c.err == nil {
			c.err = err
		}
		return nil
	}
	c.values = append(c.values, out)
	return out
}

// text is s for C, where a null byte ends a text, so one inside it is
// refused.
func (c *crossing) text(name, s string) *C.char {
	if strings.IndexByte(s, 0) >= 0 && c.err == nil {
		c.err = &Error{Status: StatusBadArgument, Message: name + " holds a null character"}
	}
	text := C.CString(s)
	c.texts = append(c.texts, text)
	return text
}

func (c *crossing) optionalText(name string, s *string) *C.char {
	if s == nil {
		return nil
	}
	return c.text(name, *s)
}

func cBool(v bool) C.int {
	if v {
		return 1
	}
	return 0
}

// optional is whether v is there and what it is, zero where it is not.
func optional[T any](v *T) (C.int, T) {
	if v == nil {
		var zero T
		return 0, zero
	}
	return 1, *v
}

// optionalBytes points at bytes that may be left out: null for nil.
func optionalBytes(b []byte) (*C.uint8_t, C.size_t) {
	if b == nil {
		return nil, 0
	}
	return bytesArg(b)
}

// takeValue reads the value a call answered with and frees it.
func takeValue[T any](value *C.TpdfValue, read func(*blockReader) T) (answer T, err error) {
	defer C.tpdf_value_free(value)
	var buffer *C.TpdfBuffer
	err = call(func() C.enum_TpdfStatus { return C.tpdf_value_encode(value, &buffer) })
	if err != nil {
		return answer, err
	}
	defer func() {
		// What a reader finds where something else belongs ends its read.
		if found := recover(); found != nil {
			wrong, ok := found.(misread)
			if !ok {
				panic(found)
			}
			err = wrong
		}
	}()
	return read(&blockReader{block: takeBuffer(buffer), value: value}), nil
}

// lastError is the facade's error the last refused call on this thread
// answered with, nil where what was refused is the host's own mistake.
func lastError() any {
	var value *C.TpdfValue
	if C.tpdf_last_error_value(&value) != C.TPDF_STATUS_OK || value == nil {
		return nil
	}
	found, err := takeValue(value, readError)
	if err != nil {
		return nil
	}
	return found
}

// misread is why a block is not the value it was read as: an engine of
// another version than this package.
type misread string

func (m misread) Error() string { return string(m) }

// blockReader reads the nodes of a block, each as what its place holds.
type blockReader struct {
	block []byte
	value *C.TpdfValue
	at    int
}

// typeOf is the type of the next node, an arm or a record, which is not
// passed.
func (r *blockReader) typeOf() uint16 {
	if tag := r.bytes(1)[0]; tag != 9 && tag != 10 {
		panic(r.wrong("a type", tag))
	}
	of := r.short()
	r.at -= 3
	return of
}

// object takes the live object the next node is out of the value.
func (r *blockReader) object(take func(*C.TpdfValue, C.uint32_t) C.enum_TpdfStatus) {
	r.tagged(11, "an object")
	place := binary.LittleEndian.Uint32(r.bytes(4))
	err := call(func() C.enum_TpdfStatus { return take(r.value, C.uint32_t(place)) })
	if err != nil {
		panic(misread(err.Error()))
	}
}

func (r *blockReader) wrong(wanted string, tag byte) misread {
	return misread(fmt.Sprintf("tinker-pdf: the engine's value has tag %d at byte %d, where %s belongs", tag, r.at-1, wanted))
}

func (r *blockReader) bytes(count uint64) []byte {
	if count > uint64(len(r.block)-r.at) {
		panic(misread(fmt.Sprintf("tinker-pdf: the engine's value ends at byte %d, inside a node", len(r.block))))
	}
	from := r.at
	r.at += int(count)
	return r.block[from:r.at]
}

func (r *blockReader) tagged(tag byte, wanted string) {
	if found := r.bytes(1)[0]; found != tag {
		panic(r.wrong(wanted, found))
	}
}

func (r *blockReader) short() uint16 { return binary.LittleEndian.Uint16(r.bytes(2)) }

func (r *blockReader) long() uint64 { return binary.LittleEndian.Uint64(r.bytes(8)) }

// nothing is whether the next node is nothing, which is passed.
func (r *blockReader) nothing() bool {
	if r.bytes(1)[0] == 0 {
		return true
	}
	r.at--
	return false
}

func (r *blockReader) bool() bool {
	switch tag := r.bytes(1)[0]; tag {
	case 1:
		return false
	case 2:
		return true
	default:
		panic(r.wrong("a boolean", tag))
	}
}

func (r *blockReader) real() float64 {
	r.tagged(5, "a number")
	return math.Float64frombits(r.long())
}

func (r *blockReader) text() string {
	r.tagged(6, "text")
	return string(r.bytes(r.long()))
}

func (r *blockReader) data() []byte {
	r.tagged(7, "bytes")
	return append([]byte{}, r.bytes(r.long())...)
}

func readInt[T ~int8 | ~int16 | ~int32 | ~int64](r *blockReader) T {
	r.tagged(3, "a signed integer")
	return T(r.long())
}

func readUint[T ~uint8 | ~uint16 | ~uint32 | ~uint64](r *blockReader) T {
	r.tagged(4, "an unsigned integer")
	return T(r.long())
}

func readRune(r *blockReader) rune { return rune(readUint[uint32](r)) }

func readOption[T any](r *blockReader, read func(*blockReader) T) *T {
	if r.nothing() {
		return nil
	}
	one := read(r)
	return &one
}

// readNilable is readOption for what has a nil of its own.
func readNilable[T any](r *blockReader, read func(*blockReader) T) T {
	if r.nothing() {
		var none T
		return none
	}
	return read(r)
}

func readList[T any](r *blockReader, read func(*blockReader) T) []T {
	r.tagged(8, "a list")
	count := r.long()
	// A node is a byte at least, so no longer list is believed.
	if count > uint64(len(r.block)-r.at) {
		panic(misread("tinker-pdf: the engine's value has a list longer than itself"))
	}
	all := make([]T, count)
	for i := range all {
		all[i] = read(r)
	}
	return all
}

// parts begins a list of so many parts.
func (r *blockReader) parts(count uint64) {
	r.tagged(8, "a list")
	if found := r.long(); found != count {
		panic(misread(fmt.Sprintf("tinker-pdf: the engine's value has %d parts, where %d belong", found, count)))
	}
}

func readResult[T, E any](r *blockReader, right func(*blockReader) T, wrong func(*blockReader) E) Result[T, E] {
	if arm, _ := r.arms(0); arm == 0 {
		one := right(r)
		return Result[T, E]{Ok: &one}
	}
	one := wrong(r)
	return Result[T, E]{Err: &one}
}

func readArm[T ~int](r *blockReader, of uint16) T {
	r.tagged(9, "an arm of an enum")
	r.ofType(of)
	return T(r.short())
}

// arms is the arm of a record of the type numbered of, and how many fields
// follow.
func (r *blockReader) arms(of uint16) (uint16, int) {
	r.tagged(10, "a record")
	r.ofType(of)
	arm := r.short()
	return arm, int(r.short())
}

// record is how many fields a record of the type numbered of has beyond the
// known ones, which a newer engine's ends in.
func (r *blockReader) record(of uint16, known int) int {
	_, fields := r.arms(of)
	return fields - known
}

func (r *blockReader) ofType(of uint16) {
	if found := r.short(); found != of {
		panic(misread(fmt.Sprintf("tinker-pdf: the engine's value is of type %d, where %d belongs", found, of)))
	}
}

func (r *blockReader) unknown(name string, arm uint16) misread {
	return misread(fmt.Sprintf("tinker-pdf: the engine's value is arm %d of %s, which this package does not know", arm, name))
}

// skip passes so many nodes, whatever they are.
func (r *blockReader) skip(count int) {
	// A list's and a record's nodes are counted when they are met.
	for left := count; left > 0; left-- {
		switch tag := r.bytes(1)[0]; tag {
		case 0, 1, 2:
		case 3, 4, 5:
			r.bytes(8)
		case 6, 7:
			r.bytes(r.long())
		case 8:
			left += int(r.long())
		case 9, 11:
			r.bytes(4)
		case 10:
			r.bytes(4)
			left += int(r.short())
		default:
			panic(r.wrong("a node", tag))
		}
	}
}

// blockWriter writes the nodes of a block.
type blockWriter struct {
	block []byte
	// The live objects the block names by their places, each a value.
	objects []*C.TpdfValue
	err     error
}

// object writes the live object valueOf makes a value of.
func (w *blockWriter) object(valueOf func(**C.TpdfValue) C.enum_TpdfStatus) {
	var value *C.TpdfValue
	err := call(func() C.enum_TpdfStatus { return valueOf(&value) })
	if err != nil {
		if w.err == nil {
			w.err = err
		}
		w.nothing()
		return
	}
	w.block = binary.LittleEndian.AppendUint32(append(w.block, 11), uint32(len(w.objects)))
	w.objects = append(w.objects, value)
}

func (w *blockWriter) short(v uint16) { w.block = binary.LittleEndian.AppendUint16(w.block, v) }

func (w *blockWriter) long(tag byte, v uint64) {
	w.block = binary.LittleEndian.AppendUint64(append(w.block, tag), v)
}

func (w *blockWriter) nothing() { w.block = append(w.block, 0) }

func (w *blockWriter) bool(v bool) {
	if v {
		w.block = append(w.block, 2)
	} else {
		w.block = append(w.block, 1)
	}
}

func (w *blockWriter) int(v int64) { w.long(3, uint64(v)) }

func (w *blockWriter) uint(v uint64) { w.long(4, v) }

func (w *blockWriter) real(v float64) { w.long(5, math.Float64bits(v)) }

func (w *blockWriter) text(v string) {
	w.long(6, uint64(len(v)))
	w.block = append(w.block, v...)
}

func (w *blockWriter) data(v []byte) {
	w.long(7, uint64(len(v)))
	w.block = append(w.block, v...)
}

func writeOption[T any](w *blockWriter, v *T, write func(*blockWriter, T)) {
	if v == nil {
		w.nothing()
	} else {
		write(w, *v)
	}
}

func writeList[T any](w *blockWriter, all []T, write func(*blockWriter, T)) {
	w.parts(uint64(len(all)))
	for _, one := range all {
		write(w, one)
	}
}

// parts begins a list of so many parts.
func (w *blockWriter) parts(count uint64) { w.long(8, count) }

func writeResult[T, E any](w *blockWriter, v Result[T, E], right func(*blockWriter, T), wrong func(*blockWriter, E)) {
	if v.Err == nil && v.Ok != nil {
		w.record(0, 0, 1)
		right(w, *v.Ok)
	} else if v.Err != nil {
		w.record(0, 1, 1)
		wrong(w, *v.Err)
	} else {
		w.nothing()
	}
}

func (w *blockWriter) arm(of uint16, arm int) {
	w.block = append(w.block, 9)
	w.short(of)
	// A number no arm has is refused by the engine, which names it.
	if arm < 0 || arm > math.MaxUint16 {
		arm = math.MaxUint16
	}
	w.short(uint16(arm))
}

// record begins a record, whose fields follow.
func (w *blockWriter) record(of, arm, fields uint16) {
	w.block = append(w.block, 10)
	w.short(of)
	w.short(arm)
	w.short(fields)
}

// value writes a value that may be nil, which is nothing.
func (w *blockWriter) value(v Value) {
	if v == nil {
		w.nothing()
	} else {
		v.write(w)
	}
}
