// Package registry gives the vector generator and the reverse tests access
// to every gocompat and deleg3 type by name, plus shared helpers.
package registry

import (
	"bytes"
	"errors"
	"fmt"
	"reflect"
	"strings"
	"unicode/utf8"

	"github.com/glycerine/greenpack/msgp"
)

// Msg is what greenpack -strict generates for each type.
type Msg interface {
	MarshalMsg([]byte) ([]byte, error)
	UnmarshalMsg([]byte) ([]byte, error)
	UnmarshalMsgStrict([]byte) error
}

// StrictVerdict is the strict decoder's verdict on in, as strict.txt and
// rust_strict.txt record it: "ok =" (it re-encodes to in), "ok <hex>" (to
// that), or "err <kind> <offset>". greenpack-rs's
// compat/src/rust_vectors.rs formats Rust's verdicts the same way.
func StrictVerdict(e Entry, in []byte) string {
	v := e.Make()
	if err := v.UnmarshalMsgStrict(in); err != nil {
		var se *msgp.StrictError
		if !errors.As(err, &se) {
			panic(fmt.Sprintf("%s: not a StrictError: %v", e.Name, err))
		}
		return fmt.Sprintf("err %v %d", se.Kind, se.Offset)
	}
	re, err := v.MarshalMsg(nil)
	if err != nil {
		panic(err)
	}
	if bytes.Equal(re, in) {
		return "ok ="
	}
	return fmt.Sprintf("ok %x", re)
}

// VectorInputs returns the (type name, input) of each line of vector
// files in the golden/lenient format, in order.
func VectorInputs(bodies ...string) (names []string, inputs [][]byte) {
	for _, body := range bodies {
		for _, l := range strings.Split(strings.TrimRight(body, "\n"), "\n") {
			f := strings.Split(l, " ")
			b := make([]byte, len(f[1])/2)
			if _, err := fmt.Sscanf(f[1], "%x", &b); err != nil && f[1] != "" {
				panic(err)
			}
			if f[1] == "" {
				b = nil
			}
			names, inputs = append(names, f[0]), append(inputs, b)
		}
	}
	return
}

// Entry is one type: its vector name and a constructor.
type Entry struct {
	Name string
	Make func() Msg
}

// Lookup finds a type by name.
func Lookup(name string) (Entry, bool) {
	for _, e := range All {
		if e.Name == name {
			return e, true
		}
	}
	return Entry{}, false
}

// HasBadUTF8 reports whether any string in v is invalid UTF-8.
func HasBadUTF8(v reflect.Value) bool {
	switch v.Kind() {
	case reflect.String:
		return !utf8.ValidString(v.String())
	case reflect.Ptr:
		return !v.IsNil() && HasBadUTF8(v.Elem())
	case reflect.Struct:
		for i := 0; i < v.NumField(); i++ {
			if v.Type().Field(i).IsExported() && HasBadUTF8(v.Field(i)) {
				return true
			}
		}
	case reflect.Slice, reflect.Array:
		if v.Type().Elem().Kind() == reflect.Uint8 {
			return false
		}
		for i := 0; i < v.Len(); i++ {
			if HasBadUTF8(v.Index(i)) {
				return true
			}
		}
	}
	return false
}

// Sane reports whether every array header in b claims no more elements
// than bytes remain. Go allocates an array's elements before reading
// them, so a huge claimed count could exhaust memory; such inputs are left
// out (both Go and Rust reject them, Rust before allocating).
func Sane(b []byte) bool {
	for i := 0; i < len(b); i++ {
		var n uint64
		switch b[i] {
		case 0xdc:
			if i+3 > len(b) {
				return true
			}
			n = uint64(b[i+1])<<8 | uint64(b[i+2])
		case 0xdd:
			if i+5 > len(b) {
				return true
			}
			n = uint64(b[i+1])<<24 | uint64(b[i+2])<<16 | uint64(b[i+3])<<8 | uint64(b[i+4])
		default:
			continue
		}
		if n > uint64(len(b)-i) {
			return false
		}
	}
	return true
}
