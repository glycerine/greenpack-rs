package registry

import (
	"bytes"
	"encoding/hex"
	"os"
	"path/filepath"
	"reflect"
	"strconv"
	"strings"
	"testing"
)

// The Rust → Go direction. Rust wrote these files
// (cargo run -p greenpack-compat --example rust_vectors); a Rust test
// keeps them current.

func vectorLines(t *testing.T, file string) [][]string {
	t.Helper()
	b, err := os.ReadFile(filepath.Join("..", "..", "test_vectors", "greenpack", file))
	if err != nil {
		t.Fatal(err)
	}
	var out [][]string
	for _, l := range strings.Split(strings.TrimRight(string(b), "\n"), "\n") {
		out = append(out, strings.Split(l, " "))
	}
	return out
}

func unhex(t *testing.T, s string) []byte {
	t.Helper()
	b, err := hex.DecodeString(s)
	if err != nil {
		t.Fatal(err)
	}
	return b
}

func entry(t *testing.T, name string) Entry {
	t.Helper()
	e, ok := Lookup(name)
	if !ok {
		t.Fatalf("unknown type %s", name)
	}
	return e
}

// TestRustGoldenDecodesInGo: Go decodes every value Rust encoded, with no
// trailing bytes, and re-encodes exactly Rust's bytes.
func TestRustGoldenDecodesInGo(t *testing.T) {
	seen := map[string]bool{}
	for _, l := range vectorLines(t, "rust_golden.txt") {
		e := entry(t, l[0])
		seen[l[0]] = true
		in := unhex(t, l[1])
		v := e.Make()
		rest, err := v.UnmarshalMsg(in)
		if err != nil {
			t.Fatalf("%s: Go rejects Rust's encoding: %v\n %s", l[0], err, l[1])
		}
		if len(rest) != 0 {
			t.Fatalf("%s: %d trailing bytes", l[0], len(rest))
		}
		re, err := v.MarshalMsg(nil)
		if err != nil {
			t.Fatal(err)
		}
		if !bytes.Equal(re, in) {
			t.Fatalf("%s: Go re-encodes Rust's bytes differently\n rust %s\n go   %x", l[0], l[1], re)
		}
	}
	for _, e := range All {
		if !seen[e.Name] {
			t.Errorf("rust_golden.txt has no %s", e.Name)
		}
	}
}

// TestRustLenientMatchesGo: on every input Rust mutated from its own
// encodings, Go's UnmarshalMsg gives Rust's lenient verdict, trailing
// count and value (compared by re-encoding). "utf8": Go accepts a string
// Rust cannot hold (PLAN.md §4.5).
func TestRustLenientMatchesGo(t *testing.T) {
	counts := map[string]int{}
	for _, l := range vectorLines(t, "rust_lenient.txt") {
		e := entry(t, l[0])
		in := unhex(t, l[1])
		if !Sane(in) {
			t.Fatalf("%s %s: Rust recorded an input Go could not safely decode", l[0], l[1])
		}
		v := e.Make()
		rest, err := v.UnmarshalMsg(in)
		verdict := l[2]
		counts[verdict]++
		switch verdict {
		case "ok":
			if err != nil {
				t.Fatalf("%s %s: Rust accepts, Go rejects: %v", l[0], l[1], err)
			}
			want, _ := strconv.Atoi(l[3])
			if len(rest) != want {
				t.Fatalf("%s %s: trailing %d, Rust says %d", l[0], l[1], len(rest), want)
			}
			re, _ := v.MarshalMsg(nil)
			wantRe := ""
			if len(l) > 4 {
				wantRe = l[4]
			}
			if hex.EncodeToString(re) != wantRe {
				t.Fatalf("%s %s: value differs\n rust %s\n go   %x", l[0], l[1], wantRe, re)
			}
		case "err":
			if err == nil {
				t.Fatalf("%s %s: Rust rejects, Go accepts", l[0], l[1])
			}
		case "utf8":
			if err != nil || !HasBadUTF8(reflect.ValueOf(v).Elem()) {
				t.Fatalf("%s %s: Rust saw invalid UTF-8; Go: err=%v", l[0], l[1], err)
			}
		default:
			t.Fatalf("bad verdict %q", verdict)
		}
	}
	if counts["ok"] < 1000 || counts["err"] < 1000 {
		t.Fatalf("corpus too small: %v", counts)
	}
}
