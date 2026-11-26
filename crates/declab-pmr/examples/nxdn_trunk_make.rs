// made by CasualArclamp
//! Write a simulated NXDN Type C trunked site to an IQ file: a NXDN48
//! control channel 50 kHz below the centre announcing its identity and
//! direct-frequency-assignment band plan (SRV_INFO, SITE_INFO), granting
//! TG 105 onto the traffic carrier 40 kHz above it (VCALL_ASSGN), where a
//! conventional call keys up. For the GUI's call following.
//!
//! `cargo run --release -p declab-pmr --example nxdn_trunk_make -- OUT.cf32 [C/N dB]`
//! then `declab-gui OUT.cf32 --rate 240000 --freq 462M --decoder voice --chan 461.95M`.

use std::io::Write;

use declab_pmr::fsk4::Iq;
use declab_pmr::nxdn::{CacMsg, Lich, Message, Rfct, Steal, sim};

const RATE: f64 = 240_000.0;
const CENTRE: f64 = 462_000_000.0;
const CC_HZ: f64 = CENTRE - 50_000.0;
const TRAFFIC_HZ: f64 = CENTRE + 37_500.0;
const SYSTEM: u32 = 0x2A1;
const SITE: u32 = 5;
const GROUP: u16 = 105;
const SOURCE: u16 = 7001;

/// Shift a baseband signal to `hz` from the centre.
fn shift(iq: &mut [Iq], hz: f64) {
    let w = std::f64::consts::TAU * hz / RATE;
    for (n, z) in iq.iter_mut().enumerate() {
        *z *= Iq::from_polar(1.0, (w * n as f64) as f32);
    }
}

/// A Type C control channel frame with a message in its CAC.
fn cac(lich: Lich, ran: u8, msg: &CacMsg) -> Vec<u8> {
    sim::frame_cac(lich, ran, msg)
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().cloned().unwrap_or_else(|| "out/sim_nxdn_trunk.cf32".into());
    let cn: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(18.0);

    // The traffic carrier: a conventional NXDN48 call on the granted
    // channel, keyed at 4 s (6 superframes of voice).
    let call_at = 4.0;
    let vcall = Message::vcall(0x01, SOURCE, GROUP, true);
    let (d2, frames) = sim::call(3, &vcall, 6);
    let traffic = sim::modulate(&d2, RATE, 0.0);
    let call_len = traffic.len() as f64 / RATE;
    let total = call_at + call_len + 8.0;

    // The control channel: identity and band plan at first, grants (twice
    // a second) while the call stands. Band plan: DFA base 400 MHz, step
    // 3.125 kHz, so OFN 462 037 500 / 3.125 + 400e6/3.125 … the traffic
    // carrier is OFN (TRAFFIC_HZ - 400 MHz) / 3125.
    let ofn = ((TRAFFIC_HZ - 400_000_000.0) / 3125.0).round() as u32;
    assert!((400_000_000.0 + 3125.0 * ofn as f64 - TRAFFIC_HZ).abs() < 1.0);
    let loc = (SYSTEM << 12) | SITE;
    let mut srv = CacMsg::default();
    srv.put(2, 6, 0x19); // SRV_INFO
    srv.put(8, 24, loc);
    srv.put(32, 16, 0x0387); // voice, data, composite CC, IP network
    let mut site = CacMsg::default();
    site.put(2, 6, 0x18); // SITE_INFO
    site.put(8, 24, loc);
    site.put(88, 24, (1 << 23) | (3 << 21) | (3 << 18)); // RCN 1, 400 MHz, 3.125 kHz
    let mut idle = CacMsg::default();
    idle.put(2, 6, 0x10); // IDLE
    let mut assgn = CacMsg::default();
    assgn.put(2, 6, 0x04); // VCALL_ASSGN
    assgn.put(16, 3, 1); // group call
    assgn.put(24, 16, u32::from(SOURCE));
    assgn.put(40, 16, u32::from(GROUP));
    assgn.put(64, 16, ofn);

    let lich = Lich::new(Rfct::Rcch, 0, Steal::Both, true);
    let mut bits = Vec::new();
    let mut k = 0usize;
    while (bits.len() as f64 / 2.0) / 2400.0 < total {
        let t = (bits.len() as f64 / 2.0) / 2400.0;
        let in_call = t >= call_at - 0.3 && t < call_at + call_len;
        let msg = match k % 4 {
            0 if in_call => &assgn,
            0 => &site,
            1 => &srv,
            _ if in_call => &assgn,
            _ => &idle,
        };
        bits.extend(cac(lich, 3, msg));
        k += 1;
    }
    let mut iq = sim::modulate(&bits, RATE, 0.0);
    iq.truncate((total * RATE) as usize);
    iq.resize((total * RATE) as usize, Iq::new(0.0, 0.0));
    shift(&mut iq, CC_HZ - CENTRE);
    let mut t = traffic;
    shift(&mut t, TRAFFIC_HZ - CENTRE);
    let start = (call_at * RATE) as usize;
    for (n, z) in t.into_iter().enumerate() {
        if let Some(x) = iq.get_mut(start + n) {
            *x += z;
        }
    }
    // Noise for the C/N in 6.25 kHz of each carrier.
    declab_pmr::fsk4::add_noise(&mut iq, RATE, cn, 6_250.0, 0.0, 43);
    iq.iter_mut().for_each(|s| *s *= 0.25);
    let mut f = std::io::BufWriter::new(std::fs::File::create(&path)?);
    for s in &iq {
        f.write_all(&s.re.to_le_bytes())?;
        f.write_all(&s.im.to_le_bytes())?;
    }
    println!(
        "{path}: {total:.1} s at {RATE} S/s centred on {:.3} MHz; control {:.3} MHz, TG {GROUP} on {:.3} MHz (OFN {ofn}) from {call_at} s ({frames} voice frames)",
        CENTRE / 1e6,
        CC_HZ / 1e6,
        TRAFFIC_HZ / 1e6
    );
    Ok(())
}
