#[path = "../src/engine.rs"]
mod engine;
use engine::World;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn js_run(input: Value) -> Value {
    let reference = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/engine.js");
    let script = "import {pathToFileURL} from 'node:url'; const {World}=await import(pathToFileURL(process.argv[1])); let t='';for await(const c of process.stdin)t+=c;const x=JSON.parse(t);const w=x.snapshot?World.from(x.snapshot):new World({...x.config,seed:x.seed});for(const code of x.genomes??[])w.intervene('inject',{genome:code});w.step(x.steps);console.log(JSON.stringify(w.snapshot()));";
    let mut p = Command::new("node")
        .args([
            "--input-type=module",
            "--eval",
            script,
            reference.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    p.stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let out = p.wait_with_output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}
fn equal(a: &Value, b: &Value, path: &str) {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => assert_eq!(a.as_f64(), b.as_f64(), "{path}"),
        (Value::Array(a), Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{path}");
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                equal(a, b, &format!("{path}/{i}"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            assert_eq!(
                a.len(),
                b.len(),
                "keys {path}: {:?} != {:?}",
                a.keys(),
                b.keys()
            );
            for (k, a) in a {
                equal(
                    a,
                    b.get(k).unwrap_or_else(|| panic!("missing {path}/{k}")),
                    &format!("{path}/{k}"),
                );
            }
        }
        _ => assert_eq!(a, b, "{path}"),
    }
}

#[test]
fn ancestor_matches_javascript_and_continues_mid_copy() {
    let config = json!({});
    let mut w = World::new(config.clone(), 19).unwrap();
    for _ in 0..3 {
        w.step(None).unwrap();
    }
    let partial = w.to_value();
    assert!(
        partial["organisms"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| !o["child"].is_null())
    );
    let mut resumed = World::from_value(partial).unwrap();
    for _ in 3..120 {
        w.step(None).unwrap();
        resumed.step(None).unwrap();
    }
    assert_eq!(w.tick(), 120);
    assert_eq!(w.to_value(), resumed.to_value());
    assert!(w.to_value()["stats"]["births"].as_u64().unwrap() > 0);
    equal(
        &w.to_value(),
        &js_run(json!({"config":config,"seed":19,"steps":120})),
        "",
    );
    let before = w.to_value();
    w.observe("summary", &json!({})).unwrap();
    assert_eq!(before, w.to_value());
}

#[test]
fn all_seventeen_opcodes_match_javascript_full_state() {
    let mut s = js_run(
        json!({"config":{"inoculate":false,"slice":1,"mutationRate":1,"insertionRate":1,"deletionRate":0},"seed":123,"steps":0,"genomes":(0..17).map(|x|vec![x]).collect::<Vec<_>>()}),
    );
    for i in [4, 15] {
        s["organisms"][i]["child"] = json!({"capacity":2,"code":[]});
        s["organisms"][i]["register"] = json!(-1);
    }
    s["organisms"][7]["child"] = json!({"capacity":2,"code":[7]});
    s["organisms"][7]["readHead"] = json!(1);
    s["organisms"][9]["register"] = json!(32767);
    s["organisms"][10]["register"] = json!(-32768);
    let mut w = World::from_value(s.clone()).unwrap();
    for _ in 0..20 {
        w.step(None).unwrap();
    }
    equal(
        &w.to_value(),
        &js_run(json!({"snapshot":s,"steps":20})),
        "all-opcodes",
    );
}

#[test]
fn no_copy_cannot_reproduce_and_histories_are_bounded() {
    let s = js_run(
        json!({"config":{"inoculate":false,"historyLimit":2,"traceLimit":0},"seed":88,"steps":0,"genomes":[[1,1,3,0,5,6,7,8]]}),
    );
    let mut w = World::from_value(s.clone()).unwrap();
    for _ in 0..500 {
        w.step(None).unwrap();
    }
    assert_eq!(w.to_value()["stats"]["births"], 0);
    assert!(w.to_value()["events"].as_array().unwrap().len() <= 2);
    equal(
        &w.to_value(),
        &js_run(json!({"snapshot":s,"steps":500})),
        "negative-control",
    );
}

#[derive(Default)]
struct Recorder {
    events: Vec<Value>,
    instructions: usize,
}
impl engine::Observer for Recorder {
    fn instruction(&mut self, _: u64, _: usize, _: u8) {
        self.instructions += 1;
    }
    fn read(&mut self, event: Value) {
        self.events.push(event);
    }
}
#[test]
fn read_uses_first_current_neighbor_and_observer_is_inert() {
    let mut s = js_run(
        json!({"config":{"inoculate":false,"slice":1},"seed":7,"steps":0,"genomes":[[0],[13],[9]]}),
    );
    s["organisms"][0]["age"] = json!(1199);
    let mut w = World::from_value(s.clone()).unwrap();
    let mut plain = World::from_value(s).unwrap();
    let mut obs = Recorder::default();
    w.step(Some(&mut obs)).unwrap();
    plain.step(None).unwrap();
    assert_eq!(w.to_value(), plain.to_value());
    assert_eq!(obs.events[0]["targetId"], 3);
    assert_eq!(obs.events[0]["value"], 9);
    assert_eq!(obs.instructions, 3);
    let c = w.census();
    assert_eq!(c["organisms"][0].as_object().unwrap().len(), 8);
    assert!(c["organisms"][0].get("trace").is_none());
    let before = w.to_value();
    w.census();
    assert_eq!(before, w.to_value());
    let lone =
        js_run(json!({"config":{"inoculate":false,"slice":1},"seed":7,"steps":0,"genomes":[[13]]}));
    let mut w = World::from_value(lone).unwrap();
    let mut obs = Recorder::default();
    w.step(Some(&mut obs)).unwrap();
    assert_eq!(obs.events[0]["success"], false);
    assert_eq!(obs.events[0]["targetCode"], Value::Null);
}

#[test]
fn long_mutating_world_and_archive_eviction_match_javascript() {
    for (config, steps) in [
        (
            json!({"maxPopulation":16,"archiveLimit":16,"lineageLimit":16,"maxAge":70,"mutationRate":0.15,"insertionRate":0.08,"deletionRate":0.08}),
            800,
        ),
        (json!({}), 2000),
    ] {
        let mut w = World::new(config.clone(), 9182).unwrap();
        for _ in 0..steps {
            w.step(None).unwrap();
        }
        equal(
            &w.to_value(),
            &js_run(json!({"config":config,"seed":9182,"steps":steps})),
            "long-world",
        );
        World::from_value(w.to_value()).unwrap();
    }
}

#[test]
fn live_writes_are_the_copy_source_not_the_birth_archive() {
    let s = js_run(
        json!({"config":{"inoculate":false,"slice":1,"mutationRate":0,"insertionRate":0,"deletionRate":0},"seed":3,"steps":0,"genomes":[[3,14,4,5,6,7,8]]}),
    );
    let mut s = s;
    s["organisms"][0]["register"] = json!(2);
    let mut w = World::from_value(s.clone()).unwrap();
    for _ in 0..3 {
        w.step(None).unwrap();
    }
    assert_eq!(w.to_value()["organisms"][0]["child"]["code"][0], 2);
    assert_eq!(w.to_value()["genomes"][0]["code"][0], 3);
    equal(
        &w.to_value(),
        &js_run(json!({"snapshot":s,"steps":3})),
        "live-copy-source",
    );
}

#[test]
fn observer_panics_do_not_change_physics() {
    struct Broken;
    impl engine::Observer for Broken {
        fn instruction(&mut self, _: u64, _: usize, _: u8) {
            panic!("test observer failure");
        }
        fn read(&mut self, _: Value) {
            panic!("test observer failure");
        }
    }
    let mut a = World::new(json!({}), 17).unwrap();
    let mut b = World::new(json!({}), 17).unwrap();
    a.step(Some(&mut Broken)).unwrap();
    b.step(None).unwrap();
    assert_eq!(a.to_value(), b.to_value());
}

#[test]
fn integer_valued_json_floats_are_numerically_compatible() {
    assert!(World::new(json!({"slice":1.0}), 1).is_ok());
    let mut s = World::new(json!({}), 1).unwrap().to_value();
    s["version"] = json!(2.0);
    s["tick"] = json!(0.0);
    s["organisms"][0]["register"] = json!(-0.0);
    s["organisms"][0]["code"][0] = json!(1.0);
    assert!(World::from_value(s).is_ok());
}

#[test]
fn snapshot_corruption_fails_closed() {
    let original = World::new(json!({}), 1).unwrap().to_value();
    for path in ["provenance", "flowCompensation"] {
        let mut s = original.clone();
        s.as_object_mut().unwrap().remove(path);
        assert!(World::from_value(s).is_err(), "missing {path}");
    }
    let mut s = original.clone();
    s["organisms"][0]
        .as_object_mut()
        .unwrap()
        .remove("parentId");
    assert!(World::from_value(s).is_err());
    for (key, value) in [
        ("ip", json!(12)),
        ("head", json!(128)),
        ("lineage", json!(999)),
        ("energy", json!(161)),
        ("code", json!([17])),
    ] {
        let mut s = original.clone();
        s["organisms"][0][key] = value;
        assert!(World::from_value(s).is_err(), "{key}");
    }
    let mut s = original.clone();
    s["flows"]["initialEnergy"] = json!(200);
    assert!(World::from_value(s).is_err());
    let mut s = original.clone();
    s["events"][0]["id"] = Value::Null;
    assert!(World::from_value(s).is_err());
    let mut s = original.clone();
    s["events"][0]["changes"] = json!({"arbitrary":1});
    assert!(World::from_value(s).is_err());
}

#[test]
fn observations_are_read_only_and_paginated() {
    let mut w = World::new(json!({}), 4).unwrap();
    for _ in 0..40 {
        w.step(None).unwrap();
    }
    let before = w.to_value();
    for (kind, p) in [
        ("survey", json!({})),
        ("population", json!({"limit":1})),
        ("lineages", json!({"aliveOnly":true})),
        ("trace", json!({"id":1})),
        ("events", json!({"since":1,"type":"birth"})),
        ("genome", json!({"id":1})),
        ("diff", json!({"a":1,"b":1})),
        ("compare", json!({"snapshot":before})),
    ] {
        let v = w.observe(kind, &p).unwrap();
        if kind == "compare" {
            assert_eq!(v["equal"], true);
        }
        assert_eq!(before, w.to_value(), "{kind}");
    }
    assert!(w.observe("population", &json!({"limit":1001})).is_err());
    assert!(w.observe("events", &json!({"unknown":1})).is_err());
    let page = w.observe("population", &json!({"limit":1})).unwrap();
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
}

#[test]
fn defaults_are_typed_and_snapshot_roundtrips() {
    let world = World::new(json!({}), 0).unwrap();
    let s = world.to_value();
    assert_eq!(s["version"], 2);
    assert_eq!(s["rng"], 1);
    assert_eq!(
        s["organisms"][0]["code"],
        json!([1, 1, 1, 1, 1, 1, 3, 4, 5, 6, 7, 8])
    );
    assert_eq!(s["flows"]["initialResources"], 6400.0);
    assert_eq!(World::from_value(s.clone()).unwrap().to_value(), s);
    assert!(World::new(json!({"patches":0}), 1).is_err());
    assert!(World::new(json!({"unknown":1}), 1).is_err());
}
