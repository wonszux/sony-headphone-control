//! Sony MDR framing. Adapted from Nullpoint and libmdr. See NOTICE.

pub(crate) const ACK: u8 = 0x01;
pub(crate) const TABLE_1: u8 = 0x0c;
pub(crate) const TABLE_2: u8 = 0x0e;
const START: u8 = 0x3e;
const END: u8 = 0x3c;
const ESCAPE: u8 = 0x3d;
const MAX_BODY: usize = 65_536;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(crate) kind: u8,
    pub(crate) sequence: u8,
    pub(crate) payload: Vec<u8>,
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte))
}

pub(crate) fn encode(kind: u8, sequence: u8, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(payload.len() + 7);
    body.extend([kind, sequence]);
    body.extend((payload.len() as u32).to_be_bytes());
    body.extend(payload);
    body.push(checksum(&body));

    let mut wire = Vec::with_capacity(body.len() + 2);
    wire.push(START);
    for byte in body {
        if matches!(byte, START | END | ESCAPE) {
            wire.extend([ESCAPE, byte & 0x2f]);
        } else {
            wire.push(byte);
        }
    }
    wire.push(END);
    wire
}

#[derive(Default)]
pub(crate) struct Decoder {
    body: Vec<u8>,
    inside: bool,
    escaping: bool,
}

impl Decoder {
    pub(crate) fn feed<'a>(&'a mut self, bytes: &'a [u8]) -> impl Iterator<Item = Frame> + 'a {
        bytes.iter().filter_map(|&byte| self.feed_byte(byte))
    }

    fn feed_byte(&mut self, byte: u8) -> Option<Frame> {
        if byte == START {
            self.body.clear();
            self.inside = true;
            self.escaping = false;
        } else if self.inside {
            if byte == END {
                self.inside = false;
                if !self.escaping {
                    return self.finish();
                }
            } else if self.body.len() == MAX_BODY {
                self.inside = false;
            } else if self.escaping {
                self.escaping = false;
                if (0x2c..=0x2e).contains(&byte) {
                    self.body.push(byte | 0x10);
                } else {
                    self.inside = false;
                }
            } else if byte == ESCAPE {
                self.escaping = true;
            } else {
                self.body.push(byte);
            }
        }
        None
    }

    fn finish(&self) -> Option<Frame> {
        let (&check, contents) = self.body.split_last()?;
        let [kind, sequence, a, b, c, d, payload @ ..] = contents else {
            return None;
        };
        let size = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
        if *sequence > 1 || size != payload.len() || checksum(contents) != check {
            return None;
        }
        if *kind == ACK && size != 0 {
            return None;
        }
        Some(Frame {
            kind: *kind,
            sequence: *sequence,
            payload: payload.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_protocol_info_and_ack_wire_bytes() {
        assert_eq!(
            encode(TABLE_1, 0, &[0, 0]),
            [0x3e, 12, 0, 0, 0, 0, 2, 0, 0, 14, 0x3c]
        );
        assert_eq!(encode(ACK, 1, &[]), [0x3e, 1, 1, 0, 0, 0, 0, 2, 0x3c]);
    }

    #[test]
    fn decodes_fragments_and_resynchronizes_after_corruption() {
        let payload = vec![END, ESCAPE, START];
        let bytes = encode(TABLE_2, 1, &payload);
        assert!(
            bytes
                .windows(6)
                .any(|bytes| bytes == [ESCAPE, 0x2c, ESCAPE, 0x2d, ESCAPE, 0x2e])
        );
        let mut decoder = Decoder::default();
        let mut corrupted = bytes.clone();
        corrupted[1] = 0x55;
        assert_eq!(decoder.feed(&corrupted).count(), 0);
        assert_eq!(decoder.feed(&[START, ESCAPE, 0x31, END]).count(), 0);
        let result: Vec<_> = bytes
            .chunks(1)
            .flat_map(|bytes| decoder.feed(bytes).collect::<Vec<_>>())
            .collect();
        assert_eq!(
            result,
            [Frame {
                kind: TABLE_2,
                sequence: 1,
                payload
            }]
        );
        assert_eq!(decoder.feed(&[bytes.clone(), bytes].concat()).count(), 2);
    }
}
