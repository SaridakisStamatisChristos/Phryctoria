//! KISS, the way a program hands frames to an outside modem such as Direwolf or
//! a radio with a modem of its own.

const END: u8 = 0xC0;
const ESC: u8 = 0xDB;
const ESC_END: u8 = 0xDC;
const ESC_ESC: u8 = 0xDD;

/// One frame for the modem to send on its first channel.
pub fn encode(frame: &[u8]) -> Vec<u8> {
    let mut out = vec![END, 0];
    for b in frame {
        match *b {
            END => out.extend([ESC, ESC_END]),
            ESC => out.extend([ESC, ESC_ESC]),
            b => out.push(b),
        }
    }
    out.push(END);
    out
}

/// Cuts the modem's stream into frames.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
    escaped: bool,
    /// Too long or badly written: skip to the next mark.
    bad: bool,
}
impl Decoder {
    const LONGEST: usize = 2048;

    pub fn push(&mut self, b: u8) -> Option<Vec<u8>> {
        if b == END {
            let good = !self.bad && !self.escaped;
            (self.escaped, self.bad) = (false, false);
            let f = std::mem::take(&mut self.buf);
            // The first byte names the channel and the kind: 0 means data.
            return (good && f.len() > 1 && f[0] & 0x0F == 0).then(|| f[1..].to_vec());
        }
        let b = match (self.escaped, b) {
            (false, ESC) => {
                self.escaped = true;
                return None;
            }
            (true, ESC_END) => END,
            (true, ESC_ESC) => ESC,
            (true, _) => {
                self.bad = true;
                b
            }
            (false, b) => b,
        };
        self.escaped = false;
        self.bad |= self.buf.len() >= Self::LONGEST;
        if !self.bad {
            self.buf.push(b);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn what_is_no_data_is_skipped() {
        let mut d = Decoder::default();
        // A setting, a broken escape, an endless line, and then a frame.
        let mut s = vec![END, 1, 50, END, 0, ESC, 7, END];
        s.extend([0; 5000]);
        s.extend(encode(b"ok"));
        let got: Vec<_> = s.iter().filter_map(|b| d.push(*b)).collect();
        assert_eq!(got, [b"ok"]);
    }
    proptest! {
        #[test]
        fn every_byte_gets_through(f in proptest::collection::vec(any::<u8>(), 1..500)) {
            let mut d = Decoder::default();
            let got: Vec<_> = encode(&f).iter().filter_map(|b| d.push(*b)).collect();
            prop_assert_eq!(got, vec![f]);
        }
    }
}
