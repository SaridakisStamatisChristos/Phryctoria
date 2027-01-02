//! AX.25 frames, the packet format that VHF and UHF data radios have spoken since
//! the 1980s, and FX.25, which adds error repair and stays readable for old
//! equipment. Both are what the Direwolf modem speaks too.

use super::rs;

const FLAG: u8 = 0x7E;
/// Address, control and protocol bytes before the payload.
pub const HEADER: usize = 16;

/// A station name of up to six letters or digits, with a number from 0 to 15.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Call {
    name: [u8; 6],
    ssid: u8,
}
/// Every unit sends to this address and ignores all others.
pub const GROUP: Call = Call {
    name: *b"PHRYKT",
    ssid: 0,
};

impl Call {
    /// Reads `NAME` or `NAME-7`.
    pub fn parse(s: &str) -> Option<Self> {
        let (name, ssid) = match s.split_once('-') {
            Some((n, d)) => (n, d.parse().ok().filter(|d| *d < 16)?),
            None => (s, 0),
        };
        let ok = (1..=6).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric());
        let mut out = [b' '; 6];
        for (o, b) in out.iter_mut().zip(name.bytes()) {
            *o = b.to_ascii_uppercase();
        }
        ok.then_some(Self { name: out, ssid })
    }
    fn write(self, bits: u8, out: &mut Vec<u8>) {
        out.extend(self.name.map(|b| b << 1));
        out.push(0x60 | self.ssid << 1 | bits);
    }
    fn read(b: &[u8; 7]) -> Self {
        let mut name = [0; 6];
        for (n, b) in name.iter_mut().zip(b) {
            *n = b >> 1;
        }
        Self {
            name,
            ssid: b[6] >> 1 & 15,
        }
    }
}

/// A frame to all units, without its check sum.
pub fn wrap(from: Call, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(HEADER + payload.len());
    GROUP.write(0x80, &mut f);
    from.write(0x01, &mut f);
    f.extend([0x03, 0xF0]); // no acknowledgement, no further protocol
    f.extend(payload);
    f
}
/// The payload of a frame to all units. None for anyone else's traffic.
pub fn unwrap(frame: &[u8]) -> Option<&[u8]> {
    let (head, payload) = frame.split_first_chunk::<HEADER>()?;
    let to: &[u8; 7] = head.first_chunk()?;
    let plain = head[13] & 1 == 1 && head[14] & 0xEF == 0x03 && head[15] == 0xF0;
    (plain && Call::read(to) == GROUP && !payload.is_empty()).then_some(payload)
}

fn checksum(bytes: &[u8]) -> u16 {
    !bytes.iter().fold(0xFFFF, |crc, b| {
        (0..8).fold(crc ^ u16::from(*b), |c, _| {
            c >> 1 ^ if c & 1 == 1 { 0x8408 } else { 0 }
        })
    })
}

fn bits(byte: u8) -> impl Iterator<Item = bool> {
    (0..8).map(move |i| byte >> i & 1 == 1)
}
fn push_byte(out: &mut Vec<bool>, byte: u8) {
    out.extend(bits(byte));
}
/// The frame with its check sum, between two flags. After five ones comes a zero,
/// so that a flag can never appear inside.
fn stuffed(frame: &[u8]) -> Vec<bool> {
    let mut out = Vec::with_capacity((frame.len() + 6) * 9);
    push_byte(&mut out, FLAG);
    let mut ones = 0;
    for b in frame
        .iter()
        .copied()
        .chain(checksum(frame).to_le_bytes())
        .flat_map(bits)
    {
        out.push(b);
        ones = if b { ones + 1 } else { 0 };
        if ones == 5 {
            out.push(false);
            ones = 0;
        }
    }
    push_byte(&mut out, FLAG);
    out
}

/// Tag, bytes on the air, and how many of them are check bytes. The tag stands at
/// the front and says which code follows.
const CODES: [(u64, usize, usize); 11] = [
    (0xB74D_B7DF_8A53_2F3E, 255, 16),
    (0x26FF_60A6_00CC_8FDE, 144, 16),
    (0xC7DC_0508_F3D9_B09E, 80, 16),
    (0x8F05_6EB4_3696_60EE, 48, 16),
    (0x6E26_0B1A_C583_5FAE, 255, 32),
    (0xFF94_DC63_4F1C_FF4E, 160, 32),
    (0x1EB7_B9CD_BC09_C00E, 96, 32),
    (0xDBF8_69BD_2DBB_1776, 64, 32),
    (0x3ADB_0C13_DEAE_2836, 255, 64),
    (0xAB69_DB6A_5431_88D6, 192, 64),
    (0x4A4A_BEC4_A724_B796, 128, 64),
];
/// Wrong bits allowed in a tag. Any two tags differ in far more than twice this.
const TAG_SLACK: u32 = 8;
/// Check bytes this program sends: 16 damaged bytes in each block are repaired.
const CHECK: usize = 32;

/// The bits of one frame, ready to send, with error repair where it fits. The
/// repaired block still holds an ordinary frame, for receivers that know no FX.25.
pub fn bits_of(frame: &[u8]) -> Vec<bool> {
    let mut plain = stuffed(frame);
    let need = plain.len().div_ceil(8);
    let code = CODES
        .iter()
        .filter(|(_, n, c)| *c == CHECK && n - c >= need)
        .min_by_key(|(_, n, _)| *n);
    let Some(&(tag, n, check)) = code else {
        return plain;
    };
    // The rest of the block is filled with flags, which continue bit by bit.
    let fill = bits(FLAG).collect::<Vec<_>>();
    let room = (n - check) * 8 - plain.len();
    plain.extend(fill.iter().cycle().take(room));
    let data: Vec<u8> = pack(&plain);
    let mut out = Vec::with_capacity((n + 8) * 8);
    for b in tag.to_le_bytes() {
        push_byte(&mut out, b);
    }
    for b in data.iter().chain(&rs::encode(&data, check)) {
        push_byte(&mut out, *b);
    }
    out
}
pub fn flags(count: usize) -> Vec<bool> {
    (0..count).flat_map(|_| bits(FLAG)).collect()
}
fn pack(bits: &[bool]) -> Vec<u8> {
    bits.chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0, |b, (i, x)| b | u8::from(*x) << i)
        })
        .collect()
}

/// Finds ordinary frames in a stream of bits.
#[derive(Default)]
struct Plain {
    recent: u8,
    ones: u32,
    frame: Vec<bool>,
    open: bool,
}
impl Plain {
    const LONGEST: usize = 8 * 1100;

    fn push(&mut self, bit: bool) -> Option<Vec<u8>> {
        self.recent = self.recent >> 1 | u8::from(bit) << 7;
        if self.recent == FLAG {
            // The flag's first seven bits have been collected too.
            let whole = self.frame.len().checked_sub(7);
            let done = whole.filter(|n| self.open && n % 8 == 0 && *n >= 8 * (HEADER + 2));
            let out = done.and_then(|n| {
                let mut f = pack(&self.frame[..n]);
                let sum = f.split_off(f.len() - 2);
                (checksum(&f).to_le_bytes()[..] == sum[..]).then_some(f)
            });
            self.frame.clear();
            (self.open, self.ones) = (true, 0);
            return out;
        }
        if !self.open {
            return None;
        }
        if bit {
            self.ones += 1;
            // Seven ones in a row mean that the sender broke off, or noise.
            if self.ones > 6 || self.frame.len() > Self::LONGEST {
                self.open = false;
                return None;
            }
            self.frame.push(true);
        } else {
            if self.ones != 5 {
                self.frame.push(false);
            }
            self.ones = 0;
        }
        None
    }
}

/// Finds frames in a stream of bits, and repairs those sent with error repair.
#[derive(Default)]
pub struct Framer {
    plain: Plain,
    tag: u64,
    block: Option<(usize, usize, Vec<bool>)>,
}
impl Framer {
    /// Frames that end with this bit, without their check sums.
    pub fn push(&mut self, bit: bool) -> Option<Vec<u8>> {
        let plain = self.plain.push(bit);
        if let Some((n, check, got)) = &mut self.block {
            got.push(bit);
            if got.len() < *n * 8 {
                return plain;
            }
            let (mut b, check) = (pack(got), *check);
            self.block = None;
            self.tag = 0;
            return plain.or_else(|| {
                rs::repair(&mut b, check)?;
                b.truncate(b.len() - check);
                let mut inner = Plain::default();
                b.into_iter().flat_map(bits).find_map(|x| inner.push(x))
            });
        }
        self.tag = self.tag >> 1 | u64::from(bit) << 63;
        let hit = CODES
            .iter()
            .find(|(t, ..)| (t ^ self.tag).count_ones() <= TAG_SLACK);
        if let Some(&(_, n, check)) = hit {
            self.block = Some((n, check, Vec::with_capacity(n * 8)));
        }
        plain
    }
    /// In the middle of a frame that is worth waiting for.
    pub fn busy(&self) -> bool {
        self.block.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn read(bits: &[bool]) -> Vec<Vec<u8>> {
        let mut f = Framer::default();
        bits.iter().filter_map(|b| f.push(*b)).collect()
    }

    #[test]
    fn the_checksum_is_the_standard_one() {
        assert_eq!(checksum(b"123456789"), 0x906E);
    }

    #[test]
    fn station_names() {
        let c = Call::parse("sv1abc-7").unwrap();
        assert_eq!((&c.name, c.ssid), (b"SV1ABC", 7));
        for bad in ["", "TOOLONG", "A-16", "A-x", "A B", "Ω"] {
            assert_eq!(Call::parse(bad), None, "{bad}");
        }
        let mut b = Vec::new();
        c.write(1, &mut b);
        assert_eq!(Call::read(b[..].first_chunk().unwrap()), c);
    }

    #[test]
    fn tags_cannot_be_confused() {
        for (i, a) in CODES.iter().enumerate() {
            for b in &CODES[i + 1..] {
                assert!((a.0 ^ b.0).count_ones() > 2 * TAG_SLACK);
            }
        }
    }

    #[test]
    fn traffic_for_others_is_ignored() {
        let f = wrap(Call::parse("UNIT1").unwrap(), b"hello");
        assert_eq!(unwrap(&f), Some(&b"hello"[..]));
        let mut other = f.clone();
        other[0] = b'X' << 1;
        assert_eq!(unwrap(&other), None);
        assert_eq!(unwrap(&f[..HEADER]), None);
        assert_eq!(unwrap(&f[..9]), None);
    }

    proptest! {
        #[test]
        fn every_frame_survives(p in proptest::collection::vec(any::<u8>(), 1..400)) {
            let f = wrap(Call::parse("UNIT1").unwrap(), &p);
            let mut s = flags(3);
            s.extend(bits_of(&f));
            s.extend(flags(2));
            let got = read(&s);
            prop_assert!(got.contains(&f));
            prop_assert!(got.iter().all(|g| *g == f));
        }
        #[test]
        fn damage_is_repaired(p in proptest::collection::vec(any::<u8>(), 1..180), seed: u64) {
            let f = wrap(Call::parse("UNIT1").unwrap(), &p);
            let mut s = bits_of(&f);
            let mut x = seed | 1;
            // Sixteen hits anywhere after the tag spoil at most sixteen bytes.
            for _ in 0..16 {
                x ^= x << 13; x ^= x >> 7; x ^= x << 17;
                let i = 64 + (x as usize) % (s.len() - 64);
                s[i] = !s[i];
            }
            prop_assert_eq!(read(&s), vec![f]);
        }
        #[test]
        fn noise_makes_no_frames(b in proptest::collection::vec(any::<bool>(), 0..20_000)) {
            prop_assert!(read(&b).is_empty());
        }
    }
}
