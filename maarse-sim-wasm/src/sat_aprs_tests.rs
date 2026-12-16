//! Tests of the satellite links and the APRS gateway in the engine.
//! Fixed seeds: the same run gives the same numbers (radiolab/RULES.md).
use super::*;
use maarse_hostrules::aprs;

/// Mainland: host 0 (Aarhus, internet), host 1 (Copenhagen, internet) over TCP,
/// handheld 2 next to host 0. Island (Bornholm): host 3 without internet and
/// handheld 4 next to it. A satellite link joins terminal 3 and ground station 0.
fn island(sat: Value, extra_events: Vec<Value>) -> Engine {
    let nodes = vec![
        json!({"kind": "host", "lat": 56.15, "lon": 10.20, "internet": true, "label": "Aarhus host"}),
        json!({"kind": "host", "lat": 55.68, "lon": 12.57, "internet": true, "label": "Copenhagen host"}),
        json!({"kind": "handheld", "lat": 56.152, "lon": 10.21}),
        json!({"kind": "host", "lat": 55.10, "lon": 14.70, "internet": false, "label": "Island host"}),
        json!({"kind": "handheld", "lat": 55.102, "lon": 14.71}),
    ];
    let mut sc = json!({
        "seed": 11, "duration_s": 6 * 3600, "mail": "",
        "nodes": nodes,
        "links": [{"a": 0, "b": 1, "kind": "tcp"}, {"a": 3, "b": 0, "kind": "sat", "label": "Island sat", "sat": sat}],
        "traffic": {"direct_per_min": 0, "channel_per_min": 0},
        "events": extra_events,
    });
    sc["features"] = json!({"backbone": true, "hold_unknown": true, "local_repair": true, "persist_known": true, "guard": true, "duty_bands": true});
    create(&sc.to_string()).unwrap()
}

fn pass_spec() -> Value {
    json!({"max_up": 100, "max_down": 100, "period_s": 5400, "length_s": 600, "offset_s": 600, "latency_s": 30, "loss_percent": 0, "budget": 40, "budget_window_s": 86400})
}


fn sat0(e: &Engine) -> Value {
    e.sat_state()["links"][0].clone()
}

fn trace_has(e: &Engine, pat: &str) -> usize {
    e.events(0, usize::MAX, &|l| l.contains(pat)).1.len()
}

#[test]
fn satellite_messages_wait_for_the_pass() {
    // The first pass opens at 600 s; a message written at 30 s must wait.
    let mut e = island(pass_spec(), vec![]);
    e.run_until(30_000, usize::MAX);
    let m = e.send_message(4, 2);
    e.run_until(590_000, usize::MAX);
    let st = sat0(&e);
    assert_eq!(st["open"], json!(false));
    assert_eq!(st["up_dir"]["sent"], json!(0), "nothing leaves while no satellite is overhead: {st}");
    assert!(st["up_dir"]["queued"].as_u64().unwrap() > 0, "the request waits in the outbox: {st}");
    assert!(e.msgs[m].delivered_ms.is_none());
    e.run_until(1_300_000, usize::MAX);
    let d = e.msgs[m].delivered_ms.unwrap_or_else(|| panic!("delivered during the first pass: {}", sat0(&e))) as f64 / 1000.0;
    assert!((600.0..=1200.0).contains(&d), "delivered at {d} s, inside the first pass window");
    let st = sat0(&e);
    assert!(st["up_dir"]["delivered"].as_u64().unwrap() >= 1);
    // Latency 30 s: nothing arrives sooner than that after the send.
    assert!(st["up_dir"]["delay_avg_s"].as_f64().unwrap() >= 30.0, "{st}");
    // Sat links are not backbone: the island host has no TCP link up.
    assert!(!e.on_backbone(3));
}

#[test]
fn alerts_go_first_on_a_tight_budget() {
    // One message per window per end and room for a whole packet in one message:
    // a message and an alert wait; the alert must be the one that goes.
    let mut spec = pass_spec();
    spec["budget"] = json!(1);
    spec["max_up"] = json!(250);
    let ev = vec![json!({"t_s": 100, "type": "alert", "from": 3, "alert": "fire", "area": {"circle": [55.10, 14.70, 20000]}, "text": "Fire"})];
    let mut e = island(spec, ev);
    e.run_until(30_000, usize::MAX);
    let m = e.send_message(4, 2);
    e.run_until(1_300_000, usize::MAX);
    let st = sat0(&e);
    assert_eq!(st["up_dir"]["sent"], json!(1), "the budget allows one message in this window: {st}");
    assert_eq!(st["up_dir"]["by_type"]["Alert"], json!(1), "{st}");
    assert!(trace_has(&e, "\"ev\":\"sat\"") >= 1);
    assert_eq!(e.events(0, usize::MAX, &|l| l.contains("\"ev\":\"sat\"") && l.contains("\"from\":3")).1.iter().filter(|l| l.contains("\"alert\":0")).count(), 1, "the alert crossed");
    assert!(e.msgs[m].delivered_ms.is_none(), "the older message is still waiting behind the alert");
    assert!(st["up_dir"]["budget_used"].as_u64().unwrap() <= 1);
}

#[test]
fn floods_and_bulk_stay_off_the_link() {
    let mut e = island(pass_spec(), vec![]);
    e.run_until(30_000, usize::MAX);
    // A public channel message on the island is a flood.
    assert!(e.say_public(4, "hello island"));
    e.run_until(2 * 3_600_000, usize::MAX);
    let st = sat0(&e);
    let kept: u64 = st["up_dir"]["kept_off_by"].as_object().unwrap().iter().filter(|(k, _)| k.contains("channel chat") || *k == "flood").map(|(_, v)| v.as_u64().unwrap_or(0)).sum();
    assert!(kept >= 1, "{st}");
    assert!(st["up_dir"]["by_type"]["Channel"].is_null(), "no channel text crossed: {st}");
    // The mainland handhelds never saw it: only the island's own two nodes did.
    assert!(e.events(0, usize::MAX, &|l| l.contains("\"ev\":\"sat\"")).1.iter().all(|l| !l.contains("hello")));
    // A file from the island is bulk: its fragments are kept off the link, however it is asked.
    let r = e.xf_send_file(4, 2, engine::transfer::ItemKind::File, 4096, "application/octet-stream", "f.bin", None);
    let _ = r;
    e.run_until(4 * 3_600_000, usize::MAX);
    let st = sat0(&e);
    assert!(st["up_dir"]["by_type"]["Fragment"].is_null(), "no file fragment crossed: {st}");
}

#[test]
fn the_budget_is_never_exceeded() {
    let mut spec = pass_spec();
    spec["budget"] = json!(3);
    spec["budget_window_s"] = json!(7200);
    let mut e = island(spec, vec![]);
    e.run_until(30_000, usize::MAX);
    for k in 0..6 {
        e.send_message(4, 2);
        e.run_until(30_000 + (k + 1) * 60_000, usize::MAX);
    }
    // Check at the end of every pass window.
    for t in [1_300_000u64, 6_300_000, 11_700_000] {
        e.run_until(t, usize::MAX);
        let st = sat0(&e);
        for d in ["up_dir", "down_dir"] {
            assert!(st[d]["budget_used"].as_u64().unwrap() <= 3, "{d} at {t}: {st}");
        }
    }
    let st = sat0(&e);
    assert!(st["up_dir"]["sent"].as_u64().unwrap() <= 3 * (11_700 / 7200 + 1), "{st}");
}

#[test]
fn loss_is_counted_and_repeatable() {
    let mut spec = pass_spec();
    spec["loss_percent"] = json!(50);
    let run = || {
        let mut e = island(spec.clone(), vec![]);
        e.run_until(30_000, usize::MAX);
        for _ in 0..5 {
            e.send_message(4, 2);
            e.run_until(e.now + 20_000, usize::MAX);
        }
        e.run_until(4 * 3_600_000, usize::MAX);
        sat0(&e)
    };
    let (a, b) = (run(), run());
    assert_eq!(a, b, "the same seed gives the same run");
    assert!(a["lost"].as_u64().unwrap() > 0, "{a}");
}

#[test]
fn a_cut_link_carries_nothing() {
    let ev = vec![json!({"t_s": 1, "type": "link", "index": 1, "up": false})];
    let mut e = island(pass_spec(), ev);
    e.run_until(30_000, usize::MAX);
    let m = e.send_message(4, 2);
    e.run_until(2 * 3_600_000, usize::MAX);
    assert!(e.msgs[m].delivered_ms.is_none());
    assert_eq!(sat0(&e)["up_dir"]["sent"], json!(0));
}

// ---------- APRS ----------

fn aprs_world(gw: Value, stations: Value) -> Engine {
    let nodes = vec![
        json!({"kind": "host", "lat": 56.00, "lon": 10.00, "internet": true, "label": "Gateway host", "precision": "km1", "aprs": gw}),
        json!({"kind": "handheld", "lat": 56.012, "lon": 10.013, "label": "Anna", "precision": "km1"}),
        json!({"kind": "handheld", "lat": 56.008, "lon": 10.021, "label": "Ben", "precision": "off"}),
        json!({"kind": "handheld", "lat": 55.995, "lon": 10.009, "label": "Cat", "precision": "precise"}),
        json!({"kind": "handheld", "lat": 55.991, "lon": 10.018, "label": "Dan", "precision": "km10"}),
    ];
    let sc = json!({"seed": 5, "duration_s": 3600, "mail": "", "nodes": nodes, "links": [],
        "traffic": {"direct_per_min": 0, "channel_per_min": 0}, "aprs_stations": stations,
        "features": {"backbone": true, "hold_unknown": true, "local_repair": true, "guard": true, "duty_bands": true}});
    create(&sc.to_string()).unwrap()
}

fn log_lines(e: &Engine) -> Vec<Value> {
    e.aprs_log(0, 100_000)["lines"].as_array().unwrap().clone()
}

fn lines_with(e: &Engine, dir: &str, pat: &str) -> Vec<String> {
    log_lines(e).iter().filter(|l| l["dir"] == dir && l["line"].as_str().unwrap().contains(pat)).map(|l| l["line"].as_str().unwrap().to_string()).collect()
}

#[test]
fn aprs_positions_follow_the_privacy_precision() {
    let mut e = aprs_world(json!({"call": "OZ1TST-10"}), json!([]));
    e.run_until(1_900_000, usize::MAX);
    let objs = lines_with(&e, "is-out", ";M");
    let hex = |i: usize| e.nodes[i].router.addr.0.iter().take(4).map(|b| format!("{b:02x}")).collect::<String>();
    // Off never leaves; Precise is finer than the gateway's 1 km limit: not sent.
    assert!(!objs.iter().any(|l| l.contains(&format!(";M{}", hex(2)))), "precision off must not leave");
    assert!(!objs.iter().any(|l| l.contains(&format!(";M{}", hex(3)))), "a 1 m position is finer than the gateway allows");
    let st = e.aprs_state();
    let blocked: Vec<u64> = st["gateways"][0]["blocked"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect();
    assert!(blocked.contains(&2) && blocked.contains(&3), "{st}");
    // km1 and km10 are sent, from the gateway's callsign, not the node's.
    for i in [0usize, 1, 4] {
        assert!(objs.iter().any(|l| l.starts_with("OZ1TST-10>APZMRS,TCPIP*:;M") && l.contains(&format!(";M{}", hex(i)))), "node {i} is reported: {objs:?}");
    }
    // The cloud's map holds the object at the centre of the 0.01 degree cell, not the exact spot.
    let anna = st["objects"].as_array().unwrap().iter().find(|o| o["name"].as_str().unwrap().starts_with(&format!("M{}", hex(1)))).unwrap();
    let (lat, lon) = (anna["lat"].as_f64().unwrap(), anna["lon"].as_f64().unwrap());
    assert!((lat - 56.012).abs() <= 0.006 && (lon - 10.013).abs() <= 0.011, "{anna}");
    assert!((lat - 56.012).abs() > 1e-5, "the exact position is not given away: {anna}");
    // At most one report per node per 10 minutes: 31 minutes, at most 4 for Anna.
    let n_anna = objs.iter().filter(|l| l.contains(&format!(";M{}", hex(1)))).count();
    assert!((1..=4).contains(&n_anna), "{n_anna} reports in 31 min");
}

#[test]
fn aprs_message_in_reaches_the_channel_with_an_ack() {
    let st = json!([{"call": "OZ9XYZ-7", "lat": 56.2, "lon": 10.4, "says": [{"t_s": 200, "text": "Anyone on the mesh?"}, {"t_s": 230, "text": "not for you", "to": "OZ5OTHER"}]}]);
    let mut e = aprs_world(json!({"call": "OZ1TST-10"}), st);
    e.run_until(600_000, usize::MAX);
    let acks = lines_with(&e, "is-out", ":ack");
    assert_eq!(acks.len(), 1, "one ack, for the message addressed to the gateway: {acks:?}");
    assert!(acks[0].starts_with("OZ1TST-10>APZMRS,TCPIP*::OZ9XYZ-7 :ack"), "{}", acks[0]);
    let a = e.aprs_state();
    let g = &a["gateways"][0];
    assert_eq!(g["msgs_in"], json!(1), "{a}");
    assert_eq!(g["not_for_us"], json!(1), "the other callsign is ignored: {a}");
    assert!(g["mesh_rx"].as_u64().unwrap() >= 1, "handhelds on the mesh got the text: {a}");
    assert_eq!(a["stations"][0]["acked"], json!(1));
}

#[test]
fn channel_text_goes_out_to_aprs_and_long_text_is_split() {
    let st = json!([{"call": "OZ9XYZ-7", "lat": 56.2, "lon": 10.4}]);
    let mut e = aprs_world(json!({"call": "OZ1TST-10", "channel": "aprs"}), st);
    e.run_until(60_000, usize::MAX);
    let long = format!("@OZ9XYZ-7 {}", "word ".repeat(20));
    assert_eq!(e.aprs_chat(1, 0, &long)["sent"], json!(true));
    e.run_until(120_000, usize::MAX);
    let out: Vec<String> = lines_with(&e, "is-out", "::OZ9XYZ-7");
    assert_eq!(out.len(), 2, "100 characters become two APRS messages of at most 67: {out:?}");
    for l in &out {
        let text = l.split("::OZ9XYZ-7 :").nth(1).unwrap();
        let body = text.split('{').next().unwrap();
        assert!(body.len() <= aprs::MAX_TEXT, "{body}");
        assert!(l.contains('{'), "a message number so the station can ack");
    }
    assert_eq!(e.aprs_state()["gateways"][0]["acks_in"], json!(2));
    // Text without @CALL stays on the mesh.
    let before = lines_with(&e, "is-out", "::").len();
    e.aprs_chat(1, 0, "just a chat");
    e.run_until(180_000, usize::MAX);
    assert_eq!(lines_with(&e, "is-out", "::").len(), before);
}

#[test]
fn aprs_rf_hears_only_stations_in_range() {
    let st = json!([
        {"call": "OZ5NR", "lat": 56.05, "lon": 10.05, "rf_only": true, "beacon_s": 60},
        {"call": "OZ5FR", "lat": 57.5, "lon": 10.05, "rf_only": true, "beacon_s": 60, "says": [{"t_s": 100, "text": "too far"}]}
    ]);
    let mut e = aprs_world(json!({"call": "OZ1TST-10", "rf": true, "rf_range_km": 30}), st);
    e.run_until(1_900_000, usize::MAX);
    assert!(!lines_with(&e, "rf-in", "OZ5NR>").is_empty(), "the near station is heard");
    assert!(lines_with(&e, "rf-in", "OZ5FR>APRS,WIDE1-1:!").is_empty(), "a station 160 km away is not heard");
    assert_eq!(e.aprs_state()["gateways"][0]["msgs_in"], json!(0), "its message never arrived");
    // Positions also go out as KISS frames that decode back to the same report.
    let rf_out = log_lines(&e).into_iter().filter(|l| l["dir"] == "rf-out" && l["line"].as_str().unwrap().contains(";M")).collect::<Vec<_>>();
    assert!(!rf_out.is_empty());
    assert!(rf_out.iter().all(|l| l["note"].as_str().unwrap().starts_with("KISS frame") && !l["note"].as_str().unwrap().contains("mismatch")));
}

#[test]
fn aprs_runs_are_repeatable() {
    let run = || {
        let mut e = aprs_world(json!({"call": "OZ1TST-10", "rf": true}), json!([]));
        e.run_until(1_200_000, usize::MAX);
        (e.aprs_log(0, 100_000), e.aprs_state())
    };
    assert_eq!(run(), run());
    // The built-in stations send a message and move.
    let (log, st) = run();
    assert!(log["lines"].as_array().unwrap().len() > 10);
    assert!(st["stations"].as_array().unwrap().len() >= 3);
}

#[test]
fn phone_aprs_lists_only_what_the_hosts_gateway_heard() {
    let st = json!([
        {"call": "OZ5NR", "lat": 56.05, "lon": 10.05, "rf_only": true, "beacon_s": 60, "symbol": "/-", "comment": "Near VHF"},
        {"call": "OZ5FR", "lat": 57.5, "lon": 10.05, "rf_only": true, "beacon_s": 60},
        {"call": "OZ2WX", "lat": 56.2, "lon": 10.4, "beacon_s": 60, "symbol": "/_", "comment": "Weather"}
    ]);
    let mut e = aprs_world(json!({"call": "OZ1TST-10", "rf": true, "rf_range_km": 30}), st);
    assert_eq!(e.phone_aprs(0)["stations"], json!([]), "nothing heard before the first beacon");
    e.run_until(300_000, usize::MAX);
    let r = e.phone_aprs(0);
    assert_eq!(r["on"], json!(true));
    let list = r["stations"].as_array().unwrap();
    let call = |c: &str| list.iter().find(|s| s["call"] == c);
    assert_eq!(call("OZ5NR").unwrap()["via"], json!("vhf"));
    assert_eq!(call("OZ5NR").unwrap()["comment"], json!("Near VHF"));
    assert_eq!(call("OZ2WX").unwrap()["via"], json!("aprs-is"));
    assert!(call("OZ5FR").is_none(), "out of VHF range: not heard");
    assert!(call("OZ2WX").unwrap()["age_s"].as_u64().unwrap() <= 60);
    // A phone on a node without a gateway sees no layer.
    assert_eq!(e.phone_aprs(1)["on"], json!(false));
}
