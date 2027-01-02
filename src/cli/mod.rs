//! Command line: keys, signed orders, a field unit and the 112 centre.

mod args;
mod cameras;
mod cell5g;
mod drill;
mod keys;
mod lora;
mod power;
mod radio;
mod serial;
mod serve;
mod web;

use args::Args;
use std::{error::Error, path::Path};

type Res<T> = Result<T, Box<dyn Error>>;

const HELP: &str = "\
Phryktoria: portable emergency alerts and SOS reports

Set up
  phryktoria init DIR [--units N] [--host NAME ...] [--demo]
      Create keys, a certificate and one operator. Private keys of people and of
      the centre are encrypted with a passphrase, unless --demo is given.
  phryktoria operator --keys DIR --name NAME
      Add an operator, or replace their token.

Signed orders (printed as hex, to paste into a unit's console)
  phryktoria sign --key FILE [--key FILE] --at LAT,LON
      --kind new|update|cancel|test    --refs ID       --hazard wildfire|earthquake|flood|storm|industrial|radiation|other
      --severity advice|severe|extreme --radius METRES --hours N   --code N   --text TEXT
      A field alert needs two officers' keys.
  phryktoria cap FILE --key FILE [--text SHORT TEXT]
      Sign a Common Alerting Protocol 1.2 message.
  phryktoria revoke --key FILE --target KEY_ID
      Stop every unit trusting a lost or captured key.

A private 5G cell for responders
  phryktoria cell5g init DIR --plmn 999-70 --band N --arfcn N
      --width MHZ (20)  --scs KHZ (30)  --tac N (1, different for each unit)
      Write settings for the core network and the base station.
  phryktoria cell5g issue DIR --holder NAME    Issue a SIM and write its card file
  phryktoria cell5g list                       Show SIMs and their holders
  phryktoria cell5g stop --imsi NUMBER         Stop a lost SIM
      --db ADDR (127.0.0.1:27017)

Run
  phryktoria serve --keys DIR --key UNIT_KEY --data DIR
      --name NAME  --at LAT,LON        --keep-days N (30)
      --public ADDR (0.0.0.0:8080)     Open Wi-Fi page, plain HTTP
      --public-tls ADDR --public-url URL   The same page with a certificate, needed for phone position
      --ops ADDR ... (127.0.0.1:8081)  Console, on one or more addresses. Other than on this machine it needs a certificate
      --tls-cert FILE --tls-key FILE
      --centre URL --centre-cert FILE  Where 112 receives reports, and the only certificate to accept
      --centre-addr IP:PORT            Its fixed address, so that no name server is needed
      --link LINK=DEVICE ...           Tie a link to a network device, for example
                                       --link cellular=wwan0 --link satellite_broadband=eth1
                                       Links: terrestrial, cellular, satellite_broadband, satellite_messaging
      --probe LINK=HOST:PORT ...       Test a link that has no device of its own
      --cell5g-switch PROGRAM          Runs with \"on\" or \"off\" to control the 5G cell for responders
      --cell5g-status URL (http://127.0.0.5:9090)
      --sensor-list FILE               Fire, flood, quake, weather and gas sensors, with their limits
      --sensors ADDR (127.0.0.1:8082)  Where the LoRaWAN server on this machine posts readings
      --battery-path DIR (/sys/class/power_supply)
      --mesh ADDR --peer ADDR ...      Carry mesh frames over UDP in place of LoRa
      --lora rnode=DEVICE|rui3=DEVICE   Mesh frames over a LoRa radio on a serial port
      --lora-mhz 869.525  --lora-dbm 14  --lora-spreading 9  --lora-khz 125
      --lora-licensed-duty PERCENT     Leave the open bands, with this share of each hour
      --power FILE                     Battery, panels, generator, and what goes off first
      --cameras FILE                   Cameras that look for smoke, heat or high water
      --smoke-model FILE               The trained network for smoke, an ONNX file
      --vhf sound=DEVICE|kiss=HOST:PORT   Mesh frames over a VHF or UHF voice radio: through a
                                       sound card, or an outside modem such as Direwolf
      --vhf-call NAME                  The unit's name on the channel, up to 6 letters or digits
      --vhf-ptt vox|rigctld=HOST:PORT|cm108=DEVICE|program=FILE   What presses the transmit button
      --vhf-duty PERCENT (25)          Most of each hour the radio may transmit
      --vhf-open-squelch               The receiver hisses all the time
  phryktoria centre --keys DIR --data DIR --tls-cert FILE --tls-key FILE
      --intake ADDR (0.0.0.0:8443)     --desk ADDR (127.0.0.1:8444)

Fire and flood forecasts
  phryktoria serve ... --region FILE   Map of the region: who is in danger, and how soon
  phryktoria drill wildfire|flood      Play an invented event through two real units and a 112 desk
      --seed N (1)  --json  --sign-after MIN (4, or \"never\" to leave the alert unsigned)
  phryktoria drill files DIR           Write the invented valley as a region file and a sensor list
  phryktoria drill wildfire|flood --to URL [--from MIN (0)]
      Send the event's sensor readings to a running unit, minute by minute.
      With PHRYKTORIA_TRAINING=START,SPEED set for every program, the clock runs faster
      and every warning goes out marked as an exercise.

Passphrases are asked for, or read from PHRYKTORIA_PASSPHRASE.
";

fn warn<T, E: std::fmt::Display>(what: &str, r: Result<T, E>) -> Option<T> {
    r.map_err(|e| eprintln!("{what}: {e}")).ok()
}

pub fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let cmd = if a.is_empty() {
        String::new()
    } else {
        a.remove(0)
    };
    let args = Args(a);
    let r = match cmd.as_str() {
        "init" => keys::init(&args),
        "operator" => keys::add_operator(
            Path::new(args.get("--keys").unwrap_or(".")),
            args.get("--name").unwrap_or(""),
        ),
        "sign" => keys::sign(&args),
        "cap" => keys::sign_cap(&args),
        "revoke" => keys::revoke(&args),
        "cell5g" => cell5g::command(&args),
        "drill" => drill::drill(&args),
        "serve" => serve::serve(&args),
        "centre" => serve::centre(&args),
        _ => {
            print!("{HELP}");
            Ok(())
        }
    };
    if let Err(e) = r {
        eprintln!("phryktoria: {e}");
        std::process::exit(1);
    }
}
