//! Compares the radio modem with Direwolf's, on the same sound.
//!
//! `modem_check send N > sound.raw` writes N frames as 16-bit sound at 48 kHz.
//! `modem_check hear < sound.raw` counts what it can read.

use phryktoria::radio::{
    ax25::{wrap, Call},
    modem::{sound, Receiver},
};
use std::io::{Read, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "send") {
        let n: u32 = args.get(1).map_or(Ok(100), |n| n.parse())?;
        let from = Call::parse("UNIT1").ok_or("call")?;
        for i in 0..n {
            let body: Vec<u8> = (0..176u32)
                .map(|k| (k * 31 + i * 97 + k * k) as u8)
                .collect();
            let s = sound(&[wrap(from, &body)], 200);
            let gap = vec![0i16; 4800];
            let bytes: Vec<u8> = s.iter().chain(&gap).flat_map(|x| x.to_le_bytes()).collect();
            std::io::stdout().write_all(&bytes)?;
        }
        return Ok(());
    }
    let mut raw = Vec::new();
    std::io::stdin().read_to_end(&mut raw)?;
    let (pairs, _) = raw.as_chunks::<2>();
    let s: Vec<i16> = pairs.iter().map(|b| i16::from_le_bytes(*b)).collect();
    println!("{}", Receiver::default().hear(&s).len());
    Ok(())
}
