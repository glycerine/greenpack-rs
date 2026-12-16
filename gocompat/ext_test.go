package gocompat

import (
	"bytes"
	"encoding/hex"
	"testing"
	"time"

	"github.com/glycerine/greenpack/msgp"
)

// goZeroUnix is time.Time{}.Unix(): Go's zero time, 0001-01-01 UTC.
const goZeroUnix = -62135596800

func hx(s string) []byte {
	b, err := hex.DecodeString(s)
	if err != nil {
		panic(err)
	}
	return b
}

// TestExtWrite pins the exact bytes greenpack v0.544.0 writes for
// time.Time and time.Duration fields (PLAN.md §3, items 10 and 11).
func TestExtWrite(t *testing.T) {
	const at = "ac41745f7a696430305f74696d"    // str "At_zid00_tim"
	const dur = "ad4475725f7a696430315f647572" // str "Dur_zid01_dur"
	cases := []struct {
		name string
		v    Times
		want string
	}{
		// Zero time is omitted; a zero Duration is still written.
		{"zero value", Times{}, "81" + dur + "c70907d30000000000000000"},
		{"unix epoch is not Go's zero time", Times{At: time.Unix(0, 0)},
			"82" + at + "c70c05" + "0000000000000000" + "00000000" + dur + "c70907d30000000000000000"},
		{"1.5s, 5ns", Times{At: time.Unix(1, 500000000), Dur: 5},
			"82" + at + "c70c05" + "0000000000000001" + "1dcd6500" + dur + "c70907d30000000000000005"},
		{"zone dropped: same instant in +01:00", Times{At: time.Unix(1, 500000000).In(time.FixedZone("X", 3600))},
			"82" + at + "c70c05" + "0000000000000001" + "1dcd6500" + dur + "c70907d30000000000000000"},
		{"pre-1970 instant", Times{At: time.Unix(-1, 0)},
			"82" + at + "c70c05" + "ffffffffffffffff" + "00000000" + dur + "c70907d30000000000000000"},
		{"negative duration", Times{Dur: -1}, "81" + dur + "c70907d3ffffffffffffffff"},
	}
	for _, c := range cases {
		b, err := c.v.MarshalMsg(nil)
		if err != nil {
			t.Fatalf("%s: %v", c.name, err)
		}
		if !bytes.Equal(b, hx(c.want)) {
			t.Errorf("%s:\n got %x\nwant %s", c.name, b, c.want)
		}
	}
}

// TestExtLenientRead pins what greenpack v0.544.0 accepts for time.Time
// and time.Duration fields (PLAN.md §4.1). strictRule names the rule in
// PLAN.md §4.2 that rejects an input Go accepts.
func TestExtLenientRead(t *testing.T) {
	at := msgp.AppendString(nil, "At_zid00_tim")
	du := msgp.AppendString(nil, "Dur_zid01_dur")
	one := func(k []byte, v string) []byte { return append(append([]byte{0x81}, k...), hx(v)...) }
	ts := func(sec, nsec string) string { return "c70c05" + sec + nsec }
	type want struct {
		ok         bool
		unix       int64
		nsec       int
		dur        time.Duration
		strictRule int
	}
	cases := []struct {
		name string
		in   []byte
		w    want
	}{
		{"time 1.5s", one(at, ts("0000000000000001", "1dcd6500")), want{true, 1, 500000000, 0, 0}},
		{"time nsec = 1e9 normalized to +1s", one(at, ts("0000000000000001", "3b9aca00")), want{true, 2, 0, 0, 12}},
		{"time nsec 0xffffffff read as -1ns", one(at, ts("0000000000000001", "ffffffff")), want{true, 0, 999999999, 0, 12}},
		{"time nil = Go zero time", one(at, "c0"), want{true, goZeroUnix, 0, 0, 5}},
		{"time as fixext8", one(at, "d7050000000000000001"), want{ok: false}},
		{"time as msgpack standard timestamp (ext -1)", one(at, "d6ff00000001"), want{ok: false}},
		{"time ext type 6", one(at, "c70c06"+"0000000000000001"+"00000000"), want{ok: false}},
		{"time ext8 length 11", one(at, "c70b05"+"0000000000000001"+"000000"), want{ok: false}},
		{"dur 5 canonical", one(du, "c70907d30000000000000005"), want{true, goZeroUnix, 0, 5, 0}},
		{"dur payload fixint, length 1", one(du, "c7010705"), want{true, goZeroUnix, 0, 5, 12}},
		{"dur payload int8 form, length 2", one(du, "c70207d005"), want{true, goZeroUnix, 0, 5, 12}},
		{"dur length 9, fixint then 8 ignored bytes", one(du, "c7090705"+"0102030405060708"), want{true, goZeroUnix, 0, 5, 12}},
		{"dur payload uint64 form", one(du, "c70907cf0000000000000005"), want{ok: false}},
		{"dur length 10", one(du, "c70a07d3000000000000000500"), want{ok: false}},
		{"dur as fixext8", one(du, "d7070000000000000005"), want{ok: false}},
		{"dur ext type 5", one(du, "c70905d30000000000000005"), want{ok: false}},
		{"dur nil = 0", one(du, "c0"), want{true, goZeroUnix, 0, 0, 5}},
		{"dur length 9 but input ends", one(du, "c70907d3000000"), want{ok: false}},
	}
	for _, c := range cases {
		var v Times
		rest, err := v.UnmarshalMsg(c.in)
		if (err == nil) != c.w.ok {
			t.Errorf("%s: err=%v, want ok=%v", c.name, err, c.w.ok)
			continue
		}
		if !c.w.ok {
			continue
		}
		if len(rest) != 0 {
			t.Errorf("%s: %d trailing bytes", c.name, len(rest))
		}
		if v.At.Unix() != c.w.unix || v.At.Nanosecond() != c.w.nsec || v.Dur != c.w.dur {
			t.Errorf("%s: got unix=%d nsec=%d dur=%d, want %d %d %d",
				c.name, v.At.Unix(), v.At.Nanosecond(), v.Dur, c.w.unix, c.w.nsec, c.w.dur)
		}
	}
}
