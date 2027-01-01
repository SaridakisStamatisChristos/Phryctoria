mod common;
use common::*;
use phryktoria::{
    alert::Kind,
    centre::Centre,
    keys::{key_id, Revocation},
    links::Link,
    mesh::*,
    node::Node,
    sos::{Need, ReportId},
    store::State,
    Priority,
};
use proptest::prelude::*;

/// A line of units where only neighbours hear each other, with random frame loss.
struct Line {
    nodes: Vec<Node>,
    loss: u32,
    rng: u64,
    sent: usize,
}
impl Line {
    fn new(n: u8, loss: u32) -> Self {
        let mut nodes: Vec<Node> = (0..n).map(node).collect();
        for x in &mut nodes {
            link(x, Link::Mesh, true, T);
        }
        Self {
            nodes,
            loss,
            rng: 0x9E37_79B9_7F4A_7C15,
            sent: 0,
        }
    }
    fn lost(&mut self) -> bool {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng % 100 < u64::from(self.loss)
    }
    fn run(&mut self, from: u64, secs: u64) {
        self.run_with(from, secs, None);
    }
    /// The last unit uploads to the centre and fetches its news.
    fn run_with(&mut self, from: u64, secs: u64, mut centre: Option<&mut Centre>) {
        for t in T + from..T + from + secs {
            if let (Some(c), Some(last)) = (centre.as_deref_mut(), self.nodes.last_mut()) {
                upload(last, c, true, t);
                for r in c.store().receipts_since(0, 100).unwrap().1 {
                    last.accept_receipt(&r, t).unwrap();
                }
            }
            for i in 0..self.nodes.len() {
                self.nodes[i].tick(t).unwrap();
                while let Some(f) = self.nodes[i].next_frame(t) {
                    self.sent += 1;
                    for j in [i.wrapping_sub(1), i + 1] {
                        if j < self.nodes.len() && !self.lost() {
                            self.nodes[j].on_frame(&f, t).unwrap();
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn alert_crosses_five_units_through_heavy_loss() {
    let mut l = Line::new(5, 30);
    l.nodes[0]
        .accept_alert(&national(&alert(7, Kind::New, 0)), T)
        .unwrap();
    l.run(0, 900);
    assert!(l.nodes.iter().all(|n| n.on_air().len() == 1));
    l.nodes[4]
        .accept_alert(&national(&alert(8, Kind::Cancel, 7)), T + 900)
        .unwrap();
    l.run(900, 900);
    assert!(
        l.nodes.iter().all(|n| n.on_air().is_empty()),
        "the cancellation must spread too"
    );
}

#[test]
fn sos_reaches_112_over_other_units_and_the_answer_returns() {
    let mut c = centre();
    let mut l = Line::new(4, 25);
    link(&mut l.nodes[3], Link::SatelliteBroadband, true, T);
    l.nodes[0]
        .accept_report(report(1, Need::Trapped), 1, T)
        .unwrap();
    l.run_with(0, 900, Some(&mut c));
    let id = ReportId([1; 16]);
    let state = |l: &Line| l.nodes[0].store().report(id).unwrap().unwrap().state;
    assert_eq!(state(&l), State::Delivered);
    assert_eq!(arrived(&c), [1], "112 sees it once");
    assert_eq!(l.nodes[0].store().queued().unwrap(), 0);
    for n in &l.nodes[1..] {
        assert!(
            n.store().report(id).unwrap().is_none(),
            "other units never see the content"
        );
    }
    c.answer(id, "Χειριστής 3", "Ερχόμαστε", T + 900)
        .ok()
        .unwrap();
    l.run_with(900, 900, Some(&mut c));
    assert_eq!(state(&l), State::Answered);
}

#[test]
fn revocation_spreads_and_shuts_out_a_captured_unit() {
    let mut l = Line::new(4, 20);
    let order = Revocation {
        target: key_id(&unit_key(0).verifying_key()),
        issued: T,
    }
    .sign(&keys().national);
    l.nodes[3].accept_revocation(&order, T).unwrap();
    l.run(0, 1500);
    l.nodes[0]
        .accept_report(report(1, Need::Medical), 1, T + 1500)
        .unwrap();
    link(&mut l.nodes[1], Link::Terrestrial, true, T + 1500);
    l.run(1500, 120);
    assert_eq!(
        l.nodes[1].store().queued().unwrap(),
        0,
        "its messages are refused next door"
    );
}

#[test]
fn forged_traffic_does_not_spread() {
    let mut l = Line::new(3, 0);
    let k = keys();
    let forged = phryktoria::alert::sign(&alert(66, Kind::New, 0), &[&k.stranger]).unwrap();
    for f in split(&[&[1u8], &forged[..]].concat(), 200, 5).unwrap() {
        l.nodes[0].on_frame(&f.encode(), T).unwrap();
    }
    l.run(0, 120);
    assert_eq!(l.sent, 0);
    assert!(l.nodes.iter().all(|n| n.on_air().is_empty()));
}

#[test]
fn airtime_stays_legal_and_alerts_keep_their_share() {
    let mut a = Airtime::new(0.10);
    let ms = Radio::default().airtime_ms(200);
    let mut sent = 0.0;
    while a.spend(ms, Priority::P1, T) {
        sent += ms;
    }
    assert!(sent <= 288_000.0);
    assert!(a.spend(ms, Priority::P0, T), "alerts still have room");
    while a.spend(ms, Priority::P0, T) {}
    assert!(a.used_ms(T) <= 360_000.0);
    assert!(a.spend(ms, Priority::P1, T + 3600), "the window rolls");
}

#[test]
fn airtime_matches_a_hand_calculation() {
    // SF7, 125 kHz, 4/5, preamble 8, 20 bytes. By hand, the
    // datasheet gives 12.25 + 43 symbols, so 55.25 x 1.024 ms = 56.576 ms.
    let r = Radio {
        spreading: 7,
        ..Radio::default()
    };
    assert!((r.airtime_ms(20) - 56.576).abs() < 1e-9);
}

proptest! {
    #[test]
    fn fragments_join_in_any_order(data in proptest::collection::vec(any::<u8>(), 1..1500), seed: u64) {
        let mut f = split(&data, 120, 3).unwrap();
        f.sort_by_key(|x| (u64::from(x.index) + 1).wrapping_mul(seed | 1));
        let mut j = Reassembler::default();
        let mut out = None;
        for x in &f {
            prop_assert!(x.encode().len() <= 120);
            out = out.or(j.push(&Frame::decode(&x.encode()).unwrap(), T));
        }
        prop_assert_eq!(out, Some(data));
        prop_assert_eq!(j.pending(), 0);
    }
    #[test]
    fn hostile_fragments_cannot_grow_memory(ids in proptest::collection::vec(any::<[u8; 8]>(), 200)) {
        let mut j = Reassembler::default();
        for id in ids {
            j.push(&Frame { id, index: 0, total: 16, hops_left: 1, body: vec![0; 100] }, T);
        }
        prop_assert!(j.pending() <= 64);
    }
}
