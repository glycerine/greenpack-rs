// Command genvectors records what Go greenpack v0.545.0 writes and accepts,
// for greenpack-rs's tests. Run from the repository root:
//
//	go run ./gocompat/genvectors -out test_vectors/greenpack
//
// It writes two files, one vector per line, fields separated by spaces:
//
//	golden.txt:  <type> <hex>
//	    Go's encoding of a zero, a fully populated and several random values
//	    of every type. Rust must decode each (strict and lenient) and
//	    re-encode the same bytes.
//
//	lenient.txt: <type> <input hex> ok <trailing byte count> <re-encoding hex>
//	             <type> <input hex> err
//	             <type> <input hex> utf8
//	    Mutations of the golden vectors, with Go's UnmarshalMsg verdict and,
//	    when it accepts, Go's re-encoding of the value it decoded. "utf8"
//	    marks inputs Go accepts with invalid UTF-8 in a string, which Rust
//	    rejects (PLAN.md §4.5).
//
// The output is deterministic. gocompat/registry lists the types; update it
// when the schemas gain or lose a struct (the Rust tests check coverage).
package main

import (
	"encoding/hex"
	"flag"
	"fmt"
	"math"
	"math/rand"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"time"

	"github.com/glycerine/greenpack-rs/gocompat/registry"
)

var durationType = reflect.TypeOf(time.Duration(0))
var timeType = reflect.TypeOf(time.Time{})

var interestingUints = []uint64{0, 1, 127, 128, 255, 256, 65535, 65536, math.MaxUint32, math.MaxUint32 + 1, math.MaxUint64}

// fill sets v to a random value. full forces every field non-empty.
func fill(v reflect.Value, r *rand.Rand, full bool, depth int) {
	t := v.Type()
	switch {
	case t == timeType:
		if !full && r.Intn(4) == 0 {
			v.Set(reflect.ValueOf(time.Time{}))
			return
		}
		secs := []int64{0, -1, 1, 1 << 40, -62135596800, math.MaxInt64, math.MinInt64, r.Int63() - r.Int63()}
		sec := secs[r.Intn(len(secs))]
		nsec := int64(r.Intn(1e9))
		if sec == -62135596800 && nsec == 0 && full {
			nsec = 1
		}
		v.Set(reflect.ValueOf(time.Unix(sec, nsec)))
		return
	case t == durationType:
		ds := []int64{0, 1, -1, math.MaxInt64, math.MinInt64, r.Int63() - r.Int63()}
		v.SetInt(ds[r.Intn(len(ds))])
		return
	}
	switch t.Kind() {
	case reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64:
		bits := t.Bits()
		x := interestingUints[r.Intn(len(interestingUints))]
		if r.Intn(2) == 0 {
			x = r.Uint64()
		}
		if bits < 64 {
			x &= 1<<bits - 1
		}
		if full && x == 0 {
			x = 1
		}
		v.SetUint(x)
	case reflect.Bool:
		v.SetBool(full || r.Intn(2) == 0)
	case reflect.String:
		v.SetString(randString(r, full))
	case reflect.Array:
		for i := 0; i < v.Len(); i++ {
			fill(v.Index(i), r, false, depth+1)
		}
	case reflect.Slice:
		n := r.Intn(4)
		if t.Elem().Kind() == reflect.Uint8 {
			n = []int{0, 1, 5, 31, 32, 255, 256, 300}[r.Intn(8)]
		}
		if depth > 3 {
			n = 0
		}
		if full && n == 0 {
			n = 1
		}
		s := reflect.MakeSlice(t, n, n)
		for i := 0; i < n; i++ {
			fill(s.Index(i), r, full && depth < 2, depth+1)
		}
		v.Set(s)
	case reflect.Struct:
		for i := 0; i < t.NumField(); i++ {
			f := t.Field(i)
			if !f.IsExported() {
				continue
			}
			if f.Name == "Critical" {
				// Only zids the struct has: strict readers reject others.
				nzids := 0
				for k := 0; k < t.NumField(); k++ {
					if z := t.Field(k).Tag.Get("zid"); z != "" && z[0] != '-' {
						nzids++
					}
				}
				var zs []uint16
				for z := 0; z < nzids; z++ {
					if r.Intn(4) == 0 || (full && z == 0) {
						zs = append(zs, uint16(z))
					}
				}
				v.Field(i).Set(reflect.ValueOf(zs))
				continue
			}
			fill(v.Field(i), r, full, depth+1)
		}
	default:
		panic(fmt.Sprintf("genvectors: no filler for %v", t))
	}
}

func randString(r *rand.Rand, full bool) string {
	n := []int{0, 1, 5, 31, 32, 255, 256}[r.Intn(7)]
	if full && n == 0 {
		n = 3
	}
	var b strings.Builder
	alphabet := []rune("abcXYZ019_ -é€😀")
	for b.Len() < n {
		b.WriteRune(alphabet[r.Intn(len(alphabet))])
	}
	return b.String()
}

var interestingBytes = []byte{0x00, 0x01, 0x7f, 0x80, 0x81, 0x8f, 0x90, 0x9f, 0xa0, 0xbf, 0xc0, 0xc1, 0xc2, 0xc3, 0xc4, 0xc5, 0xc7, 0xca, 0xcc, 0xcd, 0xcf, 0xd0, 0xd3, 0xd7, 0xd9, 0xdc, 0xde, 0xdf, 0xe0, 0xff}

func mutate(in []byte, r *rand.Rand) []byte {
	b := append([]byte(nil), in...)
	if len(b) == 0 {
		return []byte{interestingBytes[r.Intn(len(interestingBytes))]}
	}
	switch r.Intn(7) {
	case 0:
		i := r.Intn(len(b))
		b[i] ^= 1 << r.Intn(8)
	case 1:
		b[r.Intn(len(b))] = interestingBytes[r.Intn(len(interestingBytes))]
	case 2:
		b = b[:r.Intn(len(b))]
	case 3:
		i := r.Intn(len(b))
		j := i + 1 + r.Intn(min(8, len(b)-i))
		b = append(b[:i], b[j:]...)
	case 4:
		i := r.Intn(len(b) + 1)
		ins := make([]byte, 1+r.Intn(4))
		for k := range ins {
			ins[k] = interestingBytes[r.Intn(len(interestingBytes))]
		}
		b = append(b[:i], append(ins, b[i:]...)...)
	case 5:
		i := r.Intn(len(b))
		j := i + 1 + r.Intn(min(32, len(b)-i))
		at := r.Intn(len(b) + 1)
		chunk := append([]byte(nil), b[i:j]...)
		b = append(b[:at], append(chunk, b[at:]...)...)
	case 6:
		b = append(b, interestingBytes[r.Intn(len(interestingBytes))])
	}
	return b
}

func main() {
	out := flag.String("out", "test_vectors/greenpack", "output directory")
	mutations := flag.Int("mutations", 60, "mutations per small golden vector")
	maxMutate := flag.Int("max-mutate-len", 2048, "mutate golden vectors up to this length")
	structural := flag.Int("structural", 30, "structural mutations per small golden vector")
	seed := flag.Int64("seed", 20261216, "seed for values and byte mutations")
	structuralSeed := flag.Int64("structural-seed", 20261217, "seed for structural mutations")
	flag.Parse()
	if err := os.MkdirAll(*out, 0o755); err != nil {
		panic(err)
	}
	var golden, lenient strings.Builder
	r := rand.New(rand.NewSource(*seed))
	rs := rand.New(rand.NewSource(*structuralSeed)) // structural mutations
	record := func(e registry.Entry, m []byte) {
		v := e.Make()
		rest, err := v.UnmarshalMsg(m)
		switch {
		case err != nil:
			fmt.Fprintf(&lenient, "%s %x err\n", e.Name, m)
		case registry.HasBadUTF8(reflect.ValueOf(v).Elem()):
			fmt.Fprintf(&lenient, "%s %x utf8\n", e.Name, m)
		default:
			re, err := v.MarshalMsg(nil)
			if err != nil {
				panic(err)
			}
			fmt.Fprintf(&lenient, "%s %x ok %d %s\n", e.Name, m, len(rest), hex.EncodeToString(re))
		}
	}
	for _, e := range registry.All {
		var inputs [][]byte
		randoms := 4
		if strings.HasPrefix(e.Name, "deleg3.") {
			randoms = 1
		}
		for k := 0; k < 2+randoms; k++ {
			v := e.Make()
			if k > 0 {
				fill(reflect.ValueOf(v).Elem(), r, k == 1, 0)
			}
			b, err := v.MarshalMsg(nil)
			if err != nil {
				panic(fmt.Sprintf("%s: %v", e.Name, err))
			}
			fmt.Fprintf(&golden, "%s %x\n", e.Name, b)
			inputs = append(inputs, b)
		}
		for _, in := range inputs {
			if len(in) > *maxMutate {
				continue
			}
			for k := 0; k < *mutations; k++ {
				m := mutate(in, r)
				if r.Intn(3) == 0 {
					m = mutate(m, r)
				}
				if !registry.Sane(m) {
					continue
				}
				record(e, m)
			}
			for k := 0; k < *structural; k++ {
				m := structMutate(rs, in)
				if rs.Intn(3) == 0 {
					m = structMutate(rs, m)
				}
				record(e, m)
			}
		}
	}
	// strict.txt: the strict decoder's verdict on each input above, one
	// line per line of golden.txt then lenient.txt.
	var strict strings.Builder
	names, inputs := registry.VectorInputs(golden.String(), lenient.String())
	for i, name := range names {
		e, _ := registry.Lookup(name)
		fmt.Fprintln(&strict, registry.StrictVerdict(e, inputs[i]))
	}
	for name, body := range map[string]string{"golden.txt": golden.String(), "lenient.txt": lenient.String(), "strict.txt": strict.String()} {
		if err := os.WriteFile(filepath.Join(*out, name), []byte(body), 0o644); err != nil {
			panic(err)
		}
	}
}
