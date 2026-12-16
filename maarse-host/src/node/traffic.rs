//! The node's side of the Traffic view (see debug.rs): the reasons behind
//! its decisions, our own messages from sending to acknowledgement, and what
//! we are waiting for. Everything here only records; nothing changes how
//! packets are sent.
//!
//! Event kinds added here (besides `rx`, `tx`, `router`, `dht`, `log`):
//!
//! * `send`: we sent a message of our own: to whom, what kind, and how the
//!   recipient is reached at that moment (route, link, or "searching").
//! * `ack`: the acknowledgement came, after how long and over which link.
//! * `remote`: a command to a radio we administer (status, neighbours, ...)
//!   and its reply.
//! * `outcome`: what the router did with a packet we received.
//!
//! Each event that has one carries `pid` (packet ID, 16 hex digits) and our
//! own messages also `msg` (the message ID, which is the packet ID of the
//! data packet), so a client can line up one message's journey.

use super::*;
use crate::debug::hex;
use serde_json::{Value, json};

/// Kept at most this many of our own messages on their way.
const KEEP_SENT: usize = 2048;

#[derive(Default)]
pub(super) struct Traffic {
    /// Our own messages on their way: message ID -> (sent, recipient, what).
    sent: HashMap<u64, (Instant, Address, &'static str)>,
    /// The latest counters from each LoRa modem (it is asked every 10 s).
    pub(super) modem: HashMap<LinkId, (Vec<(u8, i32)>, Instant)>,
    /// Commands to a remote radio waiting for a reply: radio -> (message ID, command, sent).
    remote: HashMap<Address, (u64, String, Instant)>,
    /// DHT lookups on their way: target -> when asked.
    pub(super) dht_asked: HashMap<Address, Instant>,
}

pub(super) const WHY_BORDERCAST: &str =
    "bordercast: a route or key search that came over the internet for a node not heard on our radio stays off the air (a second search within a short time goes on the radio)";
pub(super) const WHY_PASSED_ON: &str =
    "an announce from the internet that we passed on to the radio a short time ago, unchanged: only to the internet links";

fn pending_kind(kind: &Pending) -> &'static str {
    match kind {
        Pending::Message => "message",
        Pending::FileOffer(_) => "file offer",
        Pending::FileChunk(..) => "file chunk",
        Pending::MailDelivery(_) => "mail delivery",
        Pending::MailBundle(_) => "mail bundle",
        Pending::Control => "remote command",
        Pending::MailKey(_) => "mail key",
        Pending::Probe(_) => "session test",
        Pending::Group(_) => "group",
    }
}

fn ago_text(s: u64) -> String {
    if s < 120 {
        format!("{s} s ago")
    } else if s < 7200 {
        format!("{} min ago", s / 60)
    } else {
        format!("{} h ago", s / 3600)
    }
}

impl Node {
    pub(super) fn link_name(&self, link: Option<LinkId>) -> Option<String> {
        link.and_then(|l| self.links.get(&l)).map(|(n, _)| n.clone())
    }

    /// How `dest` is reached right now, as fields and in plain words.
    pub(super) fn reach_of(&self, dest: &Address) -> Value {
        let now = self.now_ms();
        let route = self.router.routes().get(dest).map(|r| {
            let next = r.path.first().copied();
            let link = match next {
                Some(id) => self.pid_link.get(&id).filter(|(l, _)| self.links.contains_key(l)).map(|(l, _)| *l),
                None => self.heard_via.get(dest).filter(|v| self.links.contains_key(&v.0)).map(|v| v.0),
            };
            json!({
                "path": r.path.iter().map(|x| format!("{x:04x}")).collect::<Vec<_>>(),
                "hops": r.path.len(),
                "cost": r.cost,
                "age_s": now.saturating_sub(r.learned_ms) / 1000,
                "confirmed_s": (r.confirmed_ms > 0).then(|| now.saturating_sub(r.confirmed_ms) / 1000),
                "next_hop": next.map(|x| format!("{x:04x}")),
                "link": self.link_name(link),
                "link_kind": self.link_name(link).map(|n| link_kind(&n)),
            })
        });
        let heard = self.heard_via.get(dest).map(|(l, tcp, hops)| {
            json!({"link": self.link_name(Some(*l)), "internet": tcp, "hops": hops})
        });
        let dht = self.dht.store.get(dest).map(|r| json!({"gateway": hex(&r.gw.0), "endpoint": r.ep, "hops": r.hops}));
        let kind = match self.path_kind(dest) {
            PathKind::Tcp => "internet",
            PathKind::Lora => "radio",
            PathKind::Unknown => "unknown",
        };
        let summary = if let Some(r) = &route {
            let hops = r["hops"].as_u64().unwrap_or(0);
            let via = r["link"].as_str().map(|l| format!(" via {l} ({})", link_kind(l))).unwrap_or_default();
            let confirmed = r["confirmed_s"].as_u64().map(|s| format!(", confirmed {}", ago_text(s))).unwrap_or_else(|| ", not confirmed yet".into());
            if hops == 0 {
                format!("route known: direct{via}{confirmed}")
            } else {
                format!("route known: {hops} hop(s){via}{confirmed}")
            }
        } else if let Some((l, tcp, hops)) = self.heard_via.get(dest) {
            let name = self.link_name(Some(*l)).unwrap_or_else(|| "a link that is down now".into());
            let how = if *tcp { "internet" } else { "radio" };
            if *hops == 0 {
                format!("no route yet; last heard on {name} ({how}, direct): a message starts a route search")
            } else {
                format!("no route yet; last heard on {name} ({how}, {hops} hop(s)): a message starts a route search")
            }
        } else if let Some(r) = self.dht.store.get(dest) {
            format!("no route yet; the DHT says it is behind gateway {} ({})", short(&r.gw), r.ep)
        } else {
            "not heard yet: a message starts a route search on every link and a DHT lookup".into()
        };
        json!({"route": route, "heard": heard, "dht": dht, "path_kind": kind, "summary": summary})
    }

    /// We handed a message of our own to the router.
    pub(super) fn traffic_send(&mut self, dest: Address, msg_id: u64, kind: &Pending, size: usize) {
        let what = pending_kind(kind);
        if self.traffic.sent.len() >= KEEP_SENT {
            self.traffic.sent.clear();
        }
        self.traffic.sent.insert(msg_id, (Instant::now(), dest, what));
        if !crate::debug::enabled() {
            return;
        }
        let reach = self.reach_of(&dest);
        crate::debug::push(
            "send",
            json!({
                "msg": format!("{msg_id:016x}"),
                "pid": format!("{msg_id:016x}"),
                "what": what,
                "dest": hex(&dest.0),
                "name": self.ext.names.get(&dest).map(|(n, _)| String::from_utf8_lossy(n).into_owned()),
                "size": size,
                "reach": reach,
                "why": reach["summary"],
            }),
        );
    }

    /// The router says the recipient acknowledged `msg_id`.
    pub(super) fn traffic_acked(&mut self, msg_id: u64) {
        let link = self.link_name(self.rx_link);
        let kind = link.as_deref().map(link_kind);
        let sent = self.traffic.sent.remove(&msg_id);
        crate::debug::push(
            "ack",
            json!({
                "msg": format!("{msg_id:016x}"),
                "pid": format!("{msg_id:016x}"),
                "what": sent.map(|(_, _, w)| w),
                "dest": sent.map(|(_, d, _)| hex(&d.0)),
                "after_ms": sent.map(|(t, _, _)| t.elapsed().as_millis() as u64),
                "link": link,
                "link_kind": kind,
                "snr": self.rx_snr,
            }),
        );
    }

    /// A command to a radio we administer went to the router as `msg_id`.
    pub(super) fn traffic_remote(&mut self, dest: Address, msg_id: u64, frame: &[u8]) {
        let op = match Command::decode(frame) {
            Ok(c) => format!("{c:?}").split([' ', '{', '(']).next().unwrap_or("command").to_string(),
            Err(_) => "command".into(),
        };
        self.traffic.remote.insert(dest, (msg_id, op.clone(), Instant::now()));
        crate::debug::push(
            "remote",
            json!({"op": op, "state": "sent", "dest": hex(&dest.0), "msg": format!("{msg_id:016x}"), "pid": format!("{msg_id:016x}")}),
        );
    }

    /// A reply from a radio we administer.
    pub(super) fn traffic_remote_reply(&mut self, from: Address) {
        let asked = self.traffic.remote.remove(&from);
        let link = self.link_name(self.rx_link);
        let kind = link.as_deref().map(link_kind);
        crate::debug::push(
            "remote",
            json!({
                "op": asked.as_ref().map(|(_, op, _)| op.clone()),
                "state": "reply",
                "from": hex(&from.0),
                "msg": asked.as_ref().map(|(m, _, _)| format!("{m:016x}")),
                "after_ms": asked.as_ref().map(|(_, _, t)| t.elapsed().as_millis() as u64),
                "link": link,
                "link_kind": kind,
            }),
        );
    }

    /// What the router did with a packet we received (from its counters and actions).
    pub(super) fn traffic_rx_outcome(&self, data: &[u8], before: &maarse_core::router::RouterStats, actions: &[Action]) {
        if !crate::debug::enabled() {
            return;
        }
        let st = &self.router.stats;
        let deliver = actions.iter().any(|a| matches!(a, Action::Deliver { .. }));
        let forward = actions.iter().any(|a| matches!(a, Action::Transmit { .. }));
        let outcome = if st.rx_invalid > before.rx_invalid {
            "invalid: dropped"
        } else if st.bad_stamps > before.bad_stamps {
            "bad proof of work (stamp): dropped"
        } else if st.rx_duplicates > before.rx_duplicates {
            "duplicate: already seen, dropped"
        } else if deliver && forward {
            "for us, and passed on"
        } else if deliver {
            "for us (or a channel we listen to)"
        } else if forward {
            "passed on (or answered)"
        } else if self.router.role == maarse_core::router::Role::Client {
            "not for us; this node does not repeat"
        } else {
            "not for us; nothing to pass on"
        };
        let mut f = crate::debug::packet_fields(data);
        let keep: Value = json!({"pid": f["pid"].take(), "ptype": f["ptype"].take(), "outcome": outcome});
        crate::debug::push("outcome", keep);
    }

    /// The `waiting` part of the debug snapshot.
    pub(super) fn traffic_waiting(&self) -> Value {
        let now = self.now_ms();
        let name = |a: &Address| self.ext.names.get(a).map(|(n, _)| String::from_utf8_lossy(n).into_owned());
        let router: Vec<Value> = self
            .router
            .waiting()
            .map(|w| match w {
                maarse_core::router::Waiting::Ack { msg_id, ptype, dest, sent_ms, tries, held, expired } => json!({
                    "what": if held { "waits for room to be sent" } else if expired { "carried, time is over" } else { "acknowledgement" },
                    "msg": format!("{msg_id:016x}"),
                    "ptype": format!("{ptype:?}"),
                    "kind": self.traffic.sent.get(&msg_id).map(|(_, _, w)| *w),
                    "dest": hex(&dest.0),
                    "name": name(&dest),
                    "for_s": now.saturating_sub(sent_ms) / 1000,
                    "tries": tries,
                }),
                maarse_core::router::Waiting::Route { target, tries, retry_at_ms, sent, carried } => json!({
                    "what": if sent { "route search reply" } else { "route search waits for the path request quota" },
                    "dest": hex(&target.0),
                    "name": name(&target),
                    "tries": tries,
                    "retry_in_s": retry_at_ms.saturating_sub(now) / 1000,
                    "msg": carried.map(|m| format!("{m:016x}")),
                }),
                maarse_core::router::Waiting::NoRoute { msg_id, ptype, dest } => json!({
                    "what": "a route (queued until one is found)",
                    "msg": format!("{msg_id:016x}"),
                    "ptype": format!("{ptype:?}"),
                    "dest": hex(&dest.0),
                    "name": name(&dest),
                }),
            })
            .collect();
        let dht: Vec<Value> = self
            .traffic
            .dht_asked
            .iter()
            .map(|(a, t)| json!({"dest": hex(&a.0), "name": name(a), "for_s": t.elapsed().as_secs()}))
            .collect();
        let remote: Vec<Value> = self
            .traffic
            .remote
            .iter()
            .map(|(a, (m, op, t))| json!({"dest": hex(&a.0), "name": name(a), "op": op, "msg": format!("{m:016x}"), "for_s": t.elapsed().as_secs()}))
            .collect();
        let radios: Vec<Value> = self
            .traffic
            .modem
            .iter()
            .filter_map(|(l, (items, t))| {
                let name = self.links.get(l)?.0.clone();
                let get = |k: u8| items.iter().find(|(key, _)| *key == k).map(|(_, v)| *v);
                Some(json!({
                    "link": name,
                    "age_s": t.elapsed().as_secs(),
                    "tx_queue": get(stat::TX_QUEUE),
                    "duty_used_permille": get(stat::DUTY_USED_PERMILLE),
                    "duty_deferred": get(stat::DUTY_DEFERRED),
                    "cad_busy": get(stat::CAD_BUSY),
                    "airtime_ms": get(stat::AIRTIME_MS),
                    "tx_ok": get(stat::RADIO_TX_OK),
                    "tx_err": get(stat::RADIO_TX_ERR),
                    "dropped": get(stat::RADIO_DROPPED),
                    "last_snr": get(stat::LAST_SNR_DB),
                    "last_rssi": get(stat::LAST_RSSI_DBM),
                }))
            })
            .collect();
        json!({"router": router, "dht": dht, "remote": remote, "radios": radios})
    }
}
