package tinkerpdf

// The functions of Go's that C calls every function of a caller's through. A
// file with //export may only declare in its preamble, never define.

/*
#include "tinker_pdf.h"
*/
import "C"

import (
	"runtime/cgo"
	"unsafe"
)

//export tinkerGoFunction
func tinkerGoFunction(ctx unsafe.Pointer, args *C.TpdfValue) *C.TpdfValue {
	return (*(*cgo.Handle)(ctx)).Value().(*hostCall).ran(args)
}

//export tinkerGoKept
func tinkerGoKept(ctx unsafe.Pointer, args *C.TpdfValue) *C.TpdfValue {
	return keptRan(ctx, args)
}

//export tinkerGoLetGo
func tinkerGoLetGo(ctx unsafe.Pointer) { keptLetGo(ctx) }
