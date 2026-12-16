//! The README's example, with the generated code written by hand to keep
//! this crate free of a generator dependency.

use greenpack::{Error, GoTime, Msg, Reader, Step, StructSchema, Vec, decode_lenient, decode_strict, encode};

#[derive(Debug, PartialEq, Eq, Default)]
struct Hello {
    critical: Vec<u16>,
    name: String,
    nonce: [u8; 32],
    sent: GoTime,
}

impl Hello {
    const TABLE: StructSchema = StructSchema {
        name: "Hello",
        keys: &[
            b"Critical_zid00_slc",
            b"Name_zid01_str",
            b"Nonce_zid02_ary",
            b"Sent_zid03_tim",
        ],
        skip: &[false; 4],
        has_zids: true,
        num_zids: 4,
    };
    fn empty(&self, i: usize) -> bool {
        match i {
            0 => self.critical.is_empty(),
            1 => self.name.is_empty(),
            2 => false,
            _ => self.sent.is_zero(),
        }
    }
    fn read(&mut self, i: usize, r: &mut Reader<'_>) -> Result<(), Error> {
        match i {
            0 => r.read_slice(&mut self.critical, |r, e| {
                *e = r.read_u16()?;
                Ok(())
            }),
            1 => {
                self.name = r.read_string()?;
                Ok(())
            }
            2 => r.read_exact(&mut self.nonce),
            _ => {
                self.sent = r.read_time()?;
                Ok(())
            }
        }
    }
}

impl Msg for Hello {
    const SCHEMA: &'static StructSchema = &Hello::TABLE;
    fn encode(&self, out: &mut Vec<u8>) {
        let n = (0..4).filter(|&i| !self.empty(i)).count();
        greenpack::write_map_header(out, n as u32);
        if !self.empty(1) {
            greenpack::write_str(out, "Name_zid01_str");
            greenpack::write_str(out, &self.name);
        }
        greenpack::write_str(out, "Nonce_zid02_ary");
        greenpack::write_bin(out, &self.nonce);
    }
    fn decode_into(&mut self, r: &mut Reader<'_>) -> Result<(), Error> {
        let mut d = r.begin_struct(Self::SCHEMA)?;
        loop {
            let at = r.position();
            match d.next(r)? {
                Step::Done => return Ok(()),
                Step::Field(i) => {
                    self.read(i, r)?;
                    d.check_present(r, self.empty(i), at)?;
                }
                Step::Missing(i) => self.read(i, r)?,
            }
        }
    }
}

#[test]
fn readme_example() {
    let h = Hello {
        name: "x".into(),
        ..Default::default()
    };
    let bytes = encode(&h);
    assert_eq!(&bytes[..2], &[0x82, 0xae]);
    let back: Hello = decode_strict(&bytes).unwrap();
    assert_eq!(back, h);
    assert_eq!(decode_lenient::<Hello>(&bytes).unwrap().0, h);
}
