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

func readVectors(t *testing.T, file string) string {
	t.Helper()
	b, err := os.ReadFile(filepath.Join("..", "..", "test_vectors", "greenpack", file))
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

// checkStrict compares Go's strict verdict on each input of the input
// files with the line of the verdict file.
func checkStrict(t *testing.T, verdicts string, inputFiles ...string) {
	t.Helper()
	var bodies []string
	for _, f := range inputFiles {
		bodies = append(bodies, readVectors(t, f))
	}
	names, inputs := VectorInputs(bodies...)
	want := strings.Split(strings.TrimRight(readVectors(t, verdicts), "\n"), "\n")
	if len(want) != len(inputs) {
		t.Fatalf("%s has %d lines for %d inputs: regenerate it", verdicts, len(want), len(inputs))
	}
	ok := 0
	for i, name := range names {
		e := entry(t, name)
		if got := StrictVerdict(e, inputs[i]); got != want[i] {
			t.Fatalf("%s %x\n %s: %s\n go: %s", name, inputs[i], verdicts, want[i], got)
		}
		if strings.HasPrefix(want[i], "ok") {
			ok++
		}
	}
	if ok < 1000 || len(inputs)-ok < 5000 {
		t.Fatalf("corpus too small: %d accepted of %d", ok, len(inputs))
	}
}

// TestRustStrictMatchesGo (Rust → Go, strict): on every input Rust wrote,
// Go's UnmarshalMsgStrict gives Rust's strict verdict: the same value, or
// the same error kind at the same offset.
func TestRustStrictMatchesGo(t *testing.T) {
	checkStrict(t, "rust_strict.txt", "rust_golden.txt", "rust_lenient.txt")
}

// TestGoStrictVectorsCurrent: strict.txt is what Go's strict decoder says
// now (genvectors wrote it); Rust's strict_matches_go compares against it.
func TestGoStrictVectorsCurrent(t *testing.T) {
	checkStrict(t, "strict.txt", "golden.txt", "lenient.txt")
}
