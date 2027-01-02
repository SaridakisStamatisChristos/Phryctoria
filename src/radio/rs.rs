//! Reed-Solomon codes over GF(256), as FX.25 uses them: field polynomial 0x11D,
//! first root 1. The last `check` bytes of a block repair up to half as many
//! damaged ones.

struct Field {
    exp: [u8; 512],
    log: [u8; 256],
}
const fn field() -> Field {
    let (mut exp, mut log) = ([0u8; 512], [0u8; 256]);
    let (mut x, mut i) = (1u16, 0);
    while i < 255 {
        exp[i] = x as u8;
        exp[i + 255] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x > 255 {
            x ^= 0x11D;
        }
        i += 1;
    }
    Field { exp, log }
}
static F: Field = field();

fn mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    F.exp[usize::from(F.log[usize::from(a)]) + usize::from(F.log[usize::from(b)])]
}
/// `b` is never zero where this is called.
fn div(a: u8, b: u8) -> u8 {
    if a == 0 {
        return 0;
    }
    F.exp[usize::from(F.log[usize::from(a)]) + 255 - usize::from(F.log[usize::from(b)])]
}
/// Two to the power of `n`.
fn alpha(n: usize) -> u8 {
    F.exp[n % 255]
}
/// Value of a polynomial, lowest power first.
fn eval(p: &[u8], x: u8) -> u8 {
    p.iter().rev().fold(0, |acc, c| mul(acc, x) ^ c)
}

/// The check bytes for `data`. Shorter blocks count as if zeros came first.
pub fn encode(data: &[u8], check: usize) -> Vec<u8> {
    // The generator, highest power first, without its leading one.
    let mut whole = vec![1u8];
    for i in 1..=check {
        let mut next = whole.clone();
        next.push(0);
        for (n, c) in next.iter_mut().skip(1).zip(&whole) {
            *n ^= mul(*c, alpha(i));
        }
        whole = next;
    }
    let mut rem = vec![0u8; check];
    for d in data {
        let lead = d ^ rem[0];
        rem.rotate_left(1);
        rem[check - 1] = 0;
        for (r, g) in rem.iter_mut().zip(&whole[1..]) {
            *r ^= mul(lead, *g);
        }
    }
    rem
}

/// Repair `block`, whose last `check` bytes are check bytes. Returns how many
/// bytes were wrong, or none if there are too many.
pub fn repair(block: &mut [u8], check: usize) -> Option<usize> {
    let n = block.len();
    if n > 255 || n <= check {
        return None;
    }
    let syndromes = |b: &[u8]| -> Vec<u8> {
        (1..=check)
            .map(|i| b.iter().fold(0, |acc, c| mul(acc, alpha(i)) ^ c))
            .collect()
    };
    let s = syndromes(block);
    if s.iter().all(|x| *x == 0) {
        return Some(0);
    }
    // Berlekamp-Massey finds the polynomial whose roots mark the wrong bytes.
    let (mut loc, mut prev) = (vec![1u8], vec![1u8]);
    let (mut errors, mut gap, mut last) = (0usize, 1usize, 1u8);
    for i in 0..check {
        let d = (1..=errors.min(loc.len() - 1)).fold(s[i], |d, j| d ^ mul(loc[j], s[i - j]));
        if d == 0 {
            gap += 1;
            continue;
        }
        let keep = loc.clone();
        let scale = div(d, last);
        if loc.len() < prev.len() + gap {
            loc.resize(prev.len() + gap, 0);
        }
        for (j, p) in prev.iter().enumerate() {
            loc[j + gap] ^= mul(scale, *p);
        }
        if 2 * errors <= i {
            errors = i + 1 - errors;
            (prev, last, gap) = (keep, d, 1);
        } else {
            gap += 1;
        }
    }
    if errors > check / 2 {
        return None;
    }
    // Forney's formula gives each wrong byte its true value.
    let mut omega: Vec<u8> = (0..check)
        .map(|i| (0..=i.min(loc.len() - 1)).fold(0, |a, j| a ^ mul(loc[j], s[i - j])))
        .collect();
    omega.truncate(errors);
    let slope: Vec<u8> = (1..loc.len())
        .map(|i| if i % 2 == 1 { loc[i] } else { 0 })
        .collect();
    let mut found = 0;
    for (at, byte) in block.iter_mut().enumerate() {
        let power = n - 1 - at;
        let inverse = alpha(255 - power % 255);
        if eval(&loc, inverse) != 0 {
            continue;
        }
        let d = eval(&slope, inverse);
        if d == 0 {
            return None;
        }
        *byte ^= div(eval(&omega, inverse), d);
        found += 1;
    }
    // Too much damage can point to places that do not exist.
    (found == errors && syndromes(block).iter().all(|x| *x == 0)).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn half_the_check_bytes_can_be_repaired(
            data in proptest::collection::vec(any::<u8>(), 1..=191),
            pick in 0usize..3, hits in proptest::collection::vec((any::<usize>(), 1u8..), 0..=32),
        ) {
            let check = [16, 32, 64][pick];
            let mut b = data.clone();
            b.extend(encode(&data, check));
            let whole = b.clone();
            let places: std::collections::BTreeMap<usize, u8> =
                hits.into_iter().take(check / 2).map(|(i, x)| (i % b.len(), x)).collect();
            for (i, x) in &places {
                b[*i] ^= x;
            }
            prop_assert_eq!(repair(&mut b, check), Some(places.len()));
            prop_assert_eq!(b, whole);
        }
        #[test]
        fn noise_never_panics(mut b in proptest::collection::vec(any::<u8>(), 0..300), pick in 0usize..3) {
            repair(&mut b, [16, 32, 64][pick]);
        }
    }
}
