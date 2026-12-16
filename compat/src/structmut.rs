//! Structural mutations: parse a valid encoding as a msgpack tree, change
//! one thing, and write it back. These mostly make well-formed inputs that
//! only the strict rules reject: non-shortest forms, fields out of order or
//! repeated, present-but-empty fields, nil, unknown keys. gocompat's
//! genvectors/structmut.go is Go's own generator of the same kinds.

use greenpack::random::Rng;

#[derive(Clone)]
enum Kind {
    Uint(u64),
    Str(Vec<u8>),
    Bin(Vec<u8>),
    Array,
    Map,
    /// Any other value, kept as its raw encoding.
    Raw(Vec<u8>),
}

#[derive(Clone)]
struct Node {
    kind: Kind,
    /// Array elements; map keys and values, alternating.
    kids: Vec<Node>,
    /// Extra widening of the integer or length form.
    wide: usize,
}

fn leaf(kind: Kind) -> Node {
    Node {
        kind,
        kids: Vec::new(),
        wide: 0,
    }
}

fn be(b: &[u8]) -> u64 {
    b.iter().fold(0, |v, &x| v << 8 | x as u64)
}

/// Parses one value. Panics on input greenpack does not write.
fn parse(b: &[u8]) -> (Node, &[u8]) {
    let lead = b[0];
    match lead {
        0x00..=0x7f => (leaf(Kind::Uint(lead as u64)), &b[1..]),
        0xcc..=0xcf => {
            let w = 1 << (lead - 0xcc);
            (leaf(Kind::Uint(be(&b[1..1 + w]))), &b[1 + w..])
        }
        0xa0..=0xbf | 0xd9..=0xdb | 0xc4..=0xc6 => {
            let (hdr, n) = match lead {
                0xa0..=0xbf => (1, (lead & 0x1f) as usize),
                0xc4..=0xc6 => {
                    let w = 1 << (lead - 0xc4);
                    (1 + w, be(&b[1..1 + w]) as usize)
                }
                _ => {
                    let w = 1 << (lead - 0xd9);
                    (1 + w, be(&b[1..1 + w]) as usize)
                }
            };
            let data = b[hdr..hdr + n].to_vec();
            let kind = if (0xc4..=0xc6).contains(&lead) {
                Kind::Bin(data)
            } else {
                Kind::Str(data)
            };
            (leaf(kind), &b[hdr + n..])
        }
        0x80..=0x9f | 0xdc..=0xdf => {
            let is_map = matches!(lead, 0x80..=0x8f | 0xde | 0xdf);
            let (hdr, n) = match lead {
                0x80..=0x9f => (1, (lead & 0x0f) as usize),
                0xdc | 0xde => (3, be(&b[1..3]) as usize),
                _ => (5, be(&b[1..5]) as usize),
            };
            let mut node = leaf(if is_map { Kind::Map } else { Kind::Array });
            let mut rest = &b[hdr..];
            for _ in 0..if is_map { 2 * n } else { n } {
                let (k, r) = parse(rest);
                node.kids.push(k);
                rest = r;
            }
            (node, rest)
        }
        0xc0 | 0xc2 | 0xc3 => (leaf(Kind::Raw(b[..1].to_vec())), &b[1..]),
        0xc7 => {
            let n = 3 + b[1] as usize;
            (leaf(Kind::Raw(b[..n].to_vec())), &b[n..])
        }
        _ => panic!("structmut: unexpected lead byte {lead:#x}"),
    }
}

/// Appends a length header: `forms` are the lead bytes (a fix form first,
/// if any, as its base), `limits` the largest length each holds.
fn len_header(out: &mut Vec<u8>, n: usize, forms: &[u8], limits: &[usize], fix: bool, wide: usize) {
    let mut i = limits.iter().position(|&l| n <= l).unwrap();
    i = (i + wide).min(forms.len() - 1);
    if fix && i == 0 {
        out.push(forms[0] | n as u8);
        return;
    }
    out.push(forms[i]);
    match limits[i] {
        0xff => out.push(n as u8),
        0xffff => out.extend((n as u16).to_be_bytes()),
        _ => out.extend((n as u32).to_be_bytes()),
    }
}

fn write(node: &Node, out: &mut Vec<u8>) {
    const BIG: usize = u32::MAX as usize;
    match &node.kind {
        Kind::Uint(v) => {
            let limits = [0x7f, 0xff, 0xffff, 0xffff_ffff, u64::MAX];
            let i = (limits.iter().position(|&l| *v <= l).unwrap() + node.wide).min(4);
            match i {
                0 => out.push(*v as u8),
                1 => out.extend([0xcc, *v as u8]),
                2 => {
                    out.push(0xcd);
                    out.extend((*v as u16).to_be_bytes())
                }
                3 => {
                    out.push(0xce);
                    out.extend((*v as u32).to_be_bytes())
                }
                _ => {
                    out.push(0xcf);
                    out.extend(v.to_be_bytes())
                }
            }
        }
        Kind::Str(d) => {
            len_header(
                out,
                d.len(),
                &[0xa0, 0xd9, 0xda, 0xdb],
                &[0x1f, 0xff, 0xffff, BIG],
                true,
                node.wide,
            );
            out.extend(d);
        }
        Kind::Bin(d) => {
            len_header(
                out,
                d.len(),
                &[0xc4, 0xc5, 0xc6],
                &[0xff, 0xffff, BIG],
                false,
                node.wide,
            );
            out.extend(d);
        }
        Kind::Array | Kind::Map => {
            let (forms, n) = match node.kind {
                Kind::Array => ([0x90, 0xdc, 0xdd], node.kids.len()),
                _ => ([0x80, 0xde, 0xdf], node.kids.len() / 2),
            };
            len_header(out, n, &forms, &[0x0f, 0xffff, BIG], true, node.wide);
            for k in &node.kids {
                write(k, out);
            }
        }
        Kind::Raw(d) => out.extend(d),
    }
}

/// Paths to every node, depth first: each a list of child indices.
fn paths(node: &Node, at: &mut Vec<usize>, into: &mut Vec<Vec<usize>>) {
    into.push(at.clone());
    for (i, kid) in node.kids.iter().enumerate() {
        at.push(i);
        paths(kid, at, into);
        at.pop();
    }
}

fn get<'a>(root: &'a mut Node, path: &[usize]) -> &'a mut Node {
    path.iter().fold(root, |n, &i| &mut n.kids[i])
}

fn at<'a>(root: &'a Node, path: &[usize]) -> &'a Node {
    path.iter().fold(root, |n, &i| &n.kids[i])
}

/// `b` with one structural change.
pub fn mutate(b: &[u8], rng: &mut Rng) -> Vec<u8> {
    let (mut root, _) = parse(b);
    let mut all = Vec::new();
    paths(&root, &mut Vec::new(), &mut all);
    let maps: Vec<Vec<usize>> = all
        .iter()
        .filter(|p| {
            let n = at(&root, p);
            matches!(n.kind, Kind::Map) && !n.kids.is_empty()
        })
        .cloned()
        .collect();
    let op = if maps.is_empty() { 0 } else { rng.below(8) };
    if op == 0 {
        // Widen an integer or a length.
        let cands: Vec<&Vec<usize>> = all
            .iter()
            .filter(|p| !matches!(at(&root, p).kind, Kind::Raw(_)))
            .collect();
        let p = cands[rng.below(cands.len())].clone();
        get(&mut root, &p).wide = 1 + rng.below(2);
    } else {
        let p = maps[rng.below(maps.len())].clone();
        let m = get(&mut root, &p);
        let n = m.kids.len() / 2;
        let i = rng.below(n);
        let new_key = || [leaf(Kind::Str(b"New_zid99_u64".to_vec())), leaf(Kind::Uint(7))];
        match op {
            1 => {
                // Swap two adjacent entries.
                if n > 1 {
                    let j = (i + 1) % n;
                    m.kids.swap(2 * i, 2 * j);
                    m.kids.swap(2 * i + 1, 2 * j + 1);
                }
            }
            2 => {
                // Repeat an entry.
                let (k, v) = (m.kids[2 * i].clone(), m.kids[2 * i + 1].clone());
                m.kids.splice(2 * i + 2..2 * i + 2, [k, v]);
            }
            3 => {
                // Delete an entry.
                m.kids.drain(2 * i..2 * i + 2);
            }
            4 => {
                // A value made empty, keeping its kind.
                let v = &mut m.kids[2 * i + 1];
                *v = leaf(match v.kind {
                    Kind::Str(_) => Kind::Str(Vec::new()),
                    Kind::Bin(_) => Kind::Bin(Vec::new()),
                    Kind::Array => Kind::Array,
                    Kind::Map => Kind::Map,
                    _ => Kind::Uint(0),
                });
            }
            5 => m.kids[2 * i + 1] = leaf(Kind::Raw(vec![0xc0])),
            6 => m.kids.extend(new_key()),
            _ => {
                m.kids.splice(0..0, new_key());
            }
        }
    }
    let mut out = Vec::new();
    write(&root, &mut out);
    out
}
