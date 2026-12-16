package main

import (
	"encoding/binary"
	"math/rand"
)

// Structural mutations: parse a valid encoding as a msgpack tree, change
// one thing, and write it back. Unlike byte mutations, these mostly make
// well-formed inputs that only the strict rules reject: non-shortest
// forms, fields out of order or repeated, present-but-empty fields, nil,
// unknown keys. greenpack-rs's compat/src/rust_vectors.rs has its own
// generator of the same kinds, for the Rust -> Go direction.

type mnode struct {
	kind byte // 'u' uint, 's' str, 'b' bin, 'a' array, 'm' map, 'r' other
	u    uint64
	data []byte   // str/bin bytes, or the raw encoding of 'r'
	kids []*mnode // array elements; map keys and values, alternating
	wide int      // extra widening of the integer or length form
}

// parseTree parses one value from b. It panics on input it does not know:
// it only sees what greenpack writes.
func parseTree(b []byte) (*mnode, []byte) {
	lead := b[0]
	be := func(n int) uint64 {
		var v uint64
		for _, x := range b[1 : 1+n] {
			v = v<<8 | uint64(x)
		}
		return v
	}
	var n int
	switch {
	case lead <= 0x7f:
		return &mnode{kind: 'u', u: uint64(lead)}, b[1:]
	case lead >= 0xcc && lead <= 0xcf:
		w := 1 << (lead - 0xcc)
		return &mnode{kind: 'u', u: be(w)}, b[1+w:]
	case lead >= 0xa0 && lead <= 0xbf, lead >= 0xd9 && lead <= 0xdb, lead >= 0xc4 && lead <= 0xc6:
		kind, hdr := byte('s'), 1
		switch {
		case lead <= 0xbf:
			n = int(lead & 0x1f)
		case lead <= 0xc6:
			kind, hdr = 'b', 1+(1<<(lead-0xc4))
			n = int(be(hdr - 1))
		default:
			hdr = 1 + (1 << (lead - 0xd9))
			n = int(be(hdr - 1))
		}
		return &mnode{kind: kind, data: b[hdr : hdr+n]}, b[hdr+n:]
	case lead >= 0x90 && lead <= 0x9f, lead == 0xdc, lead == 0xdd, lead >= 0x80 && lead <= 0x8f, lead == 0xde, lead == 0xdf:
		kind, hdr := byte('a'), 1
		switch {
		case lead <= 0x8f:
			kind, n = 'm', int(lead&0x0f)
		case lead <= 0x9f:
			n = int(lead & 0x0f)
		case lead == 0xdc || lead == 0xde:
			hdr, n = 3, int(be(2))
		default:
			hdr, n = 5, int(be(4))
		}
		if lead == 0xde || lead == 0xdf {
			kind = 'm'
		}
		nd := &mnode{kind: kind}
		count := n
		if kind == 'm' {
			count = 2 * n
		}
		rest := b[hdr:]
		for i := 0; i < count; i++ {
			var k *mnode
			k, rest = parseTree(rest)
			nd.kids = append(nd.kids, k)
		}
		return nd, rest
	case lead == 0xc2, lead == 0xc3, lead == 0xc0:
		return &mnode{kind: 'r', data: b[:1]}, b[1:]
	case lead == 0xc7:
		size := 3 + int(b[1])
		return &mnode{kind: 'r', data: b[:size]}, b[size:]
	}
	panic("parseTree: unexpected lead byte")
}

func appendLen(out []byte, n int, forms []byte, limits []int, wide int) []byte {
	// forms[i] is the lead byte of form i (forms[0] may be a fix base);
	// limits[i] the largest length it holds; sizes 0 (fix), 1, 2, 4.
	i := 0
	for n > limits[i] {
		i++
	}
	i += wide
	if i >= len(forms) {
		i = len(forms) - 1
	}
	if limits[0] <= 0x1f && i == 0 && forms[0]&0x0f == 0 { // a fix form
		return append(out, forms[0]|byte(n))
	}
	out = append(out, forms[i])
	switch limits[i] {
	case 0xff:
		return append(out, byte(n))
	case 0xffff:
		return binary.BigEndian.AppendUint16(out, uint16(n))
	}
	return binary.BigEndian.AppendUint32(out, uint32(n))
}

func (nd *mnode) appendTo(out []byte) []byte {
	switch nd.kind {
	case 'u':
		forms := []byte{0, 0xcc, 0xcd, 0xce, 0xcf}
		limits := []uint64{0x7f, 0xff, 0xffff, 0xffffffff, 1<<64 - 1}
		i := 0
		for nd.u > limits[i] {
			i++
		}
		i += nd.wide
		if i >= len(forms) {
			i = len(forms) - 1
		}
		switch i {
		case 0:
			return append(out, byte(nd.u))
		case 1:
			return append(out, 0xcc, byte(nd.u))
		case 2:
			return binary.BigEndian.AppendUint16(append(out, 0xcd), uint16(nd.u))
		case 3:
			return binary.BigEndian.AppendUint32(append(out, 0xce), uint32(nd.u))
		}
		return binary.BigEndian.AppendUint64(append(out, 0xcf), nd.u)
	case 's':
		out = appendLen(out, len(nd.data), []byte{0xa0, 0xd9, 0xda, 0xdb}, []int{0x1f, 0xff, 0xffff, 1<<32 - 1}, nd.wide)
		return append(out, nd.data...)
	case 'b':
		out = appendLen(out, len(nd.data), []byte{0xc4, 0xc5, 0xc6}, []int{0xff, 0xffff, 1<<32 - 1}, nd.wide)
		return append(out, nd.data...)
	case 'a':
		out = appendLen(out, len(nd.kids), []byte{0x90, 0xdc, 0xdd}, []int{0x0f, 0xffff, 1<<32 - 1}, nd.wide)
	case 'm':
		out = appendLen(out, len(nd.kids)/2, []byte{0x80, 0xde, 0xdf}, []int{0x0f, 0xffff, 1<<32 - 1}, nd.wide)
	case 'r':
		return append(out, nd.data...)
	}
	for _, k := range nd.kids {
		out = k.appendTo(out)
	}
	return out
}

func (nd *mnode) all(into []*mnode) []*mnode {
	into = append(into, nd)
	for _, k := range nd.kids {
		into = k.all(into)
	}
	return into
}

// structMutate returns b with one structural change.
func structMutate(rng *rand.Rand, b []byte) []byte {
	root, _ := parseTree(b)
	nodes := root.all(nil)
	var maps []*mnode
	for _, nd := range nodes {
		if nd.kind == 'm' && len(nd.kids) > 0 {
			maps = append(maps, nd)
		}
	}
	op := rng.Intn(8)
	if len(maps) == 0 {
		op = 0
	}
	switch op {
	case 0: // widen an integer or a length
		var cands []*mnode
		for _, nd := range nodes {
			if nd.kind != 'r' {
				cands = append(cands, nd)
			}
		}
		cands[rng.Intn(len(cands))].wide = 1 + rng.Intn(2)
	default:
		m := maps[rng.Intn(len(maps))]
		n := len(m.kids) / 2
		i := rng.Intn(n)
		k, v := m.kids[2*i], m.kids[2*i+1]
		switch op {
		case 1: // swap two adjacent entries
			if n > 1 {
				j := (i + 1) % n
				m.kids[2*i], m.kids[2*i+1], m.kids[2*j], m.kids[2*j+1] = m.kids[2*j], m.kids[2*j+1], k, v
			}
		case 2: // repeat an entry
			m.kids = append(m.kids[:2*i+2], append([]*mnode{k, v}, m.kids[2*i+2:]...)...)
		case 3: // delete an entry
			m.kids = append(m.kids[:2*i], m.kids[2*i+2:]...)
		case 4: // a value made empty, keeping its kind
			*v = mnode{kind: v.kind}
			if v.kind == 'r' {
				*v = mnode{kind: 'u'}
			}
		case 5: // a value made nil
			*v = mnode{kind: 'r', data: []byte{0xc0}}
		case 6: // an unknown key after the others
			m.kids = append(m.kids, &mnode{kind: 's', data: []byte("New_zid99_u64")}, &mnode{kind: 'u', u: 7})
		case 7: // an unknown key before the others
			m.kids = append([]*mnode{{kind: 's', data: []byte("New_zid99_u64")}, {kind: 'u', u: 7}}, m.kids...)
		}
	}
	return root.appendTo(nil)
}
