// made by CasualArclamp
//! The trunk queue end to end: a decoder's `Sink::trunk` is queued per VFO
//! and handed to the app through `Host::take_trunk` / `take_all_trunk`.
//!
//! A mock decoder emits a status and a grant on every block, so the test only
//! checks the plumbing, not any real protocol.

use declab_api::{
    Block, Decoder, DecoderFactory, DecoderInfo, Family, GrantKind, InputSpec, Lock, Sink,
    TrunkChannel, TrunkGrant, TrunkIdentity, TrunkProtocol, TrunkStatus,
};
use declab_core::Iq;
use declab_engine::{Host, HostOptions};
use declab_io::IqSource;

/// A source of `left` silent samples, then end of stream.
struct Src {
    left: usize,
    block: usize,
}

impl IqSource for Src {
    fn read(&mut self, out: &mut Vec<Iq>) -> declab_core::Result<usize> {
        let n = self.left.min(self.block).min(out.capacity().max(self.block));
        out.clear();
        out.resize(n, Iq::new(0.0, 0.0));
        self.left -= n;
        Ok(n)
    }
    fn sample_rate(&self) -> f64 {
        24_000.0
    }
    fn describe(&self) -> String {
        "trunk queue test".into()
    }
}

/// A decoder that reports one trunk grant per block.
struct TrunkDec;

impl Decoder for TrunkDec {
    fn process(&mut self, _b: &Block<'_>, out: &mut Sink) {
        out.lock = Lock::Locked;
        let identity = TrunkIdentity {
            protocol: TrunkProtocol::P25,
            nac: Some(0x293),
            control_hz: 851_000_000.0,
            ..TrunkIdentity::default()
        };
        out.trunk.status = Some(TrunkStatus {
            identity: identity.clone(),
            locked: true,
            control_hz: 851_000_000.0,
            ..TrunkStatus::default()
        });
        out.trunk.grants.push(TrunkGrant {
            identity,
            kind: GrantKind::GroupVoice,
            group: Some(4001),
            source: Some(1234),
            target: None,
            channel: TrunkChannel { hz: Some(852_000_000.0), raw: "1-10".into(), ..TrunkChannel::default() },
            encrypted: false,
            emergency: false,
            priority: None,
            call: None,
            at_s: 0.0,
        });
    }
}

struct Factory;

impl DecoderFactory for Factory {
    fn info(&self) -> DecoderInfo {
        DecoderInfo { id: "trunk-test", name: "trunk-test", family: Family::Voice, standard: "", summary: "" }
    }
    fn input(&self, _rate: f64) -> InputSpec {
        InputSpec { sample_rate: Some(24_000.0), bandwidth_hz: 25_000.0, block_len: 1_024 }
    }
    fn create(&self) -> Box<dyn Decoder> {
        Box::new(TrunkDec)
    }
}

static FACTORY: Factory = Factory;

#[test]
fn a_decoders_trunk_report_reaches_take_all_trunk() {
    let src = Src { left: 48_000, block: 1_024 };
    let mut host = Host::start(
        Box::new(src),
        HostOptions { pace_files: false, loop_files: false, waterfall: false, ..HostOptions::default() },
    );
    let id = host.add_vfo(&FACTORY, 0.0, 25_000.0).unwrap();
    assert_eq!(id, 0);

    // Wait for the worker to process at least one block and queue its report.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut got = Vec::new();
    while std::time::Instant::now() < deadline {
        got = host.take_all_trunk();
        if !got.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!got.is_empty(), "no trunk report was queued");

    // The per-VFO drain is empty once taken.
    assert!(host.take_trunk(id).is_empty());
    let (vfo, report) = &got[0];
    assert_eq!(*vfo, id);
    let status = report.status.as_ref().unwrap();
    assert_eq!(status.identity.protocol, TrunkProtocol::P25);
    assert_eq!(status.identity.nac, Some(0x293));
    assert_eq!(report.grants[0].group, Some(4001));
    assert_eq!(report.grants[0].source, Some(1234));
}
