// Package registry gives the vector generator and the reverse tests access
// to every gocompat and deleg3 type by name, plus shared helpers.
package registry

import (
	"reflect"
	"unicode/utf8"
)

// Msg is what greenpack generates for each type.
type Msg interface {
	MarshalMsg([]byte) ([]byte, error)
	UnmarshalMsg([]byte) ([]byte, error)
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
