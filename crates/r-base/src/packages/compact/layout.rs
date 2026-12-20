//! Shared traversal for the build-time packer and runtime unpacker. The
//! pinned, uncompressed RBG1 layout follows r_core::rbg1::parse_node.
//! Only the storage changes. The R decoder still receives the original bytes.
pub enum Field {
    Tag,
    Meta,
    Length,
    Reference,
    Integer,
    Raw,
}
pub const COLUMNS: usize = Field::Raw as usize + 1;
pub const MAX_BYTES: usize = 4 * 1024 * 1024;

pub trait Frame {
    fn tag(&mut self) -> Option<u8>;
    fn word(&mut self, field: Field) -> Option<u32>;
    fn raw(&mut self, len: usize) -> Option<()>;

    fn transfer(&mut self) -> Option<()> {
        use Field::*;
        self.raw(25)?; // Magic, version, compression flag and payload sizes.
        let count = self.word(Length)?;
        for _ in 1..count {
            let tag = self.tag()?;
            self.word(Meta)?;
            match tag {
                // Symbols, strings (including NA), builtins and namespaces.
                1 | 2 | 16 | 17 | 46 => {
                    let len = self.word(Length)?;
                    if len != u32::MAX {
                        self.raw(len as usize)?;
                    }
                }
                // Atomic vectors have an attribute reference before the data.
                3..=6 | 8 => {
                    let n = self.word(Length)? as usize;
                    self.word(Reference)?;
                    match tag {
                        3 | 4 => {
                            for _ in 0..n {
                                self.word(Integer)?;
                            }
                        }
                        5 => self.raw(n.checked_mul(8)?)?,
                        6 => self.raw(n.checked_mul(16)?)?,
                        _ => self.raw(n)?,
                    }
                }
                // Reference vectors, including the attribute slot.
                7 | 9 | 10 | 18 | 19 => {
                    let n = self.word(Length)?;
                    for _ in 0..=n {
                        self.word(Reference)?;
                    }
                }
                11..=15 | 47 | 48 => {
                    if tag == 14 {
                        self.raw(1)?; // Environment lock flag.
                    }
                    let slots = if matches!(tag, 14 | 47) { 3 } else { 4 };
                    for _ in 0..slots {
                        self.word(Reference)?;
                    }
                }
                40..=45 => {} // Singleton nodes.
                50 => {
                    for _ in 0..self.word(Length)? {
                        let n = self.word(Length)?;
                        self.raw(n as usize)?;
                    }
                }
                _ => return None,
            }
        }
        Some(())
    }
}
