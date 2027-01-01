//! Keys, operators and signed orders.

use super::{args::Args, Res};
use ed25519_dalek::SigningKey;
use phryktoria::random::{rng, Rng};
use phryktoria::{
    alert::{self, Alert, Hazard, Kind, Severity},
    api::{OperatorEntry, Operators},
    cap,
    keys::{lock_key, read_key, KeyEntry, Keyring, Revocation, Role},
    now,
    wire::{hex, unhex},
};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};
use x25519_dalek::{PublicKey, StaticSecret};

// ---- keys ----

pub fn ask() -> std::io::Result<String> {
    std::env::var("PHRYKTORIA_PASSPHRASE").or_else(|_| rpassword::prompt_password("Passphrase: "))
}
pub fn signing_key(path: impl AsRef<Path>) -> Res<SigningKey> {
    Ok(SigningKey::from_bytes(&*read_key(path.as_ref(), ask)?))
}

pub fn write_secret(path: &Path, text: &str) -> std::io::Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)?.write_all(text.as_bytes())
}

pub fn init(args: &Args) -> Res<()> {
    let dir = args.first("DIR")?;
    let pass = if args.has("--demo") {
        None
    } else {
        Some(ask()?)
    };
    if pass.as_ref().is_some_and(|p| p.chars().count() < 12) {
        return Err("use a passphrase of at least 12 characters".into());
    }
    fs::create_dir_all(dir)?;
    let mut ring = Vec::new();
    let mut make = |file: &str, holder: &str, role: Role, pass: Option<&str>| -> Res<()> {
        let k = SigningKey::generate(&mut rng());
        write_secret(
            &dir.join(format!("{file}.key")),
            &lock_key(k.as_bytes(), pass)?,
        )?;
        ring.push(KeyEntry {
            holder: holder.into(),
            role,
            public: hex(k.verifying_key().as_bytes()),
        });
        Ok(())
    };
    make("national", "GR-Alert", Role::National, pass.as_deref())?;
    make("officer-a", "Officer A", Role::Field, pass.as_deref())?;
    make("officer-b", "Officer B", Role::Field, pass.as_deref())?;
    make("centre-sign", "112", Role::Centre, pass.as_deref())?;
    for n in 1..=args.num("--units", 2u8)? {
        // A unit must start with nobody there, so its own key cannot ask.
        make(&format!("unit-{n}"), &format!("Unit {n}"), Role::Unit, None)?;
    }
    let open = StaticSecret::random_from_rng(&mut rng());
    write_secret(
        &dir.join("centre-open.key"),
        &lock_key(open.as_bytes(), pass.as_deref())?,
    )?;
    fs::write(
        dir.join("centre.pub"),
        hex(PublicKey::from(&open).as_bytes()),
    )?;
    fs::write(
        dir.join("keyring.json"),
        serde_json::to_string_pretty(&ring)?,
    )?;

    let mut names: Vec<String> = args.all("--host").into_iter().map(Into::into).collect();
    names.extend(["localhost".into(), "127.0.0.1".into()]);
    let cert = rcgen::generate_simple_self_signed(names)?;
    fs::write(dir.join("tls.crt"), cert.cert.pem())?;
    write_secret(&dir.join("tls.key"), &cert.signing_key.serialize_pem())?;
    add_operator(dir, "Operator 1")?;
    println!(
        "Keys are in {}. A unit needs only its own key, keyring.json, centre.pub and tls.crt.",
        dir.display()
    );
    Ok(())
}

pub fn add_operator(dir: &Path, name: &str) -> Res<()> {
    if name.is_empty() {
        return Err("missing --name".into());
    }
    let path = dir.join("operators.json");
    let mut list: Vec<OperatorEntry> = match fs::read_to_string(&path) {
        Ok(t) => serde_json::from_str(&t)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let mut b = [0u8; 32];
    rng().fill_bytes(&mut b);
    let token = hex(&b);
    list.retain(|o| o.name != name);
    list.push(OperatorEntry {
        name: name.into(),
        token_sha256: hex(&Sha256::digest(&token)),
    });
    fs::write(&path, serde_json::to_string_pretty(&list)?)?;
    println!("Token for {name}, shown once: {token}");
    Ok(())
}
pub fn operators(keys: &Path) -> Res<Operators> {
    let list = serde_json::from_str(&fs::read_to_string(keys.join("operators.json"))?)?;
    Operators::new(list).ok_or_else(|| "operators.json is damaged".into())
}

// ---- signed orders ----

pub fn sign(args: &Args) -> Res<()> {
    let keys = args
        .all("--key")
        .into_iter()
        .map(signing_key)
        .collect::<Res<Vec<_>>>()?;
    let kind: Kind = args.word("--kind", "new")?;
    let t = now();
    let a = Alert {
        id: rng().next_u64().max(1),
        kind,
        refs: args.num("--refs", 0)?,
        hazard: args.word::<Hazard>("--hazard", "wildfire")?,
        severity: args.word::<Severity>("--severity", "severe")?,
        centre: args.place()?.ok_or("missing --at")?,
        radius_m: args.num("--radius", 5000)?,
        starts: t,
        expires: t + 3600 * args.num("--hours", 6u64)?,
        code: args.num("--code", if kind == Kind::Cancel { 199 } else { 101 })?,
        text: args.get("--text").unwrap_or("").to_owned(),
    };
    print_signed(&a, &keys)
}
pub fn sign_cap(args: &Args) -> Res<()> {
    let xml = fs::read_to_string(args.first("FILE")?)?;
    let a = cap::import(&xml, args.get("--text"), now())?;
    let keys = args
        .all("--key")
        .into_iter()
        .map(signing_key)
        .collect::<Res<Vec<_>>>()?;
    print_signed(&a, &keys)
}
/// Sign, then check the result as a unit would, so mistakes show up here.
fn print_signed(a: &Alert, keys: &[SigningKey]) -> Res<()> {
    let signed = alert::sign(a, &keys.iter().collect::<Vec<_>>())?;
    let mut ring = Keyring::default();
    for (i, k) in keys.iter().enumerate() {
        ring.trust(k.verifying_key(), Role::National, &i.to_string());
    }
    alert::verify(&signed, &ring, now())?;
    eprintln!("{}", serde_json::to_string_pretty(a)?);
    println!("{}", hex(&signed));
    Ok(())
}
pub fn revoke(args: &Args) -> Res<()> {
    let target = unhex(args.need("--target")?)
        .and_then(|b| b.try_into().ok())
        .ok_or("--target needs 8 hex digits")?;
    println!(
        "{}",
        hex(&Revocation {
            target,
            issued: now()
        }
        .sign(&signing_key(args.need("--key")?)?))
    );
    Ok(())
}
