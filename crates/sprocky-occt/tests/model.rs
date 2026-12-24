//! End-to-end tests through the command layer, checked against analytic values.

use sprocky_core::{Command, Engine, Response};
use sprocky_occt::OcctKernel;
use std::f64::consts::PI;

fn send(engine: &mut Engine<OcctKernel>, json: &str) -> Response {
    let command: Command = serde_json::from_str(json).expect("valid command json");
    engine.apply(command)
}

fn ok(engine: &mut Engine<OcctKernel>, json: &str) -> Response {
    let r = send(engine, json);
    assert!(r.ok, "expected success, got {:?}", r.error);
    r
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * b.abs().max(1.0)
}

/// 40 x 30 x 10 plate.
fn plate(engine: &mut Engine<OcctKernel>) {
    ok(engine, r#"{"cmd":"add","feature":{"id":"s1","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[40,30]}}]}}"#);
    ok(engine, r#"{"cmd":"add","feature":{"id":"pad","type":"extrude","sketch":"s1","extent":{"type":"blind","distance":10}}}"#);
}

const HOLE_SKETCH: &str = r#"{"cmd":"add","feature":{"id":"s2","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[20,15],"radius":5}}]}}"#;

#[test]
fn plate_with_through_hole_matches_analytic_volume() {
    let mut e = Engine::new(OcctKernel);
    plate(&mut e);
    ok(&mut e, HOLE_SKETCH);
    let r = ok(&mut e, r#"{"cmd":"add","feature":{"id":"hole","type":"extrude","sketch":"s2","op":"cut","extent":{"type":"through_all"}}}"#);
    let body = r.state.body.unwrap();
    assert!(close(body.volume, 40.0 * 30.0 * 10.0 - PI * 25.0 * 10.0), "volume {}", body.volume);
    assert_eq!(body.faces, 7);
    assert_eq!(body.bbox_max, [40.0, 30.0, 10.0]);
}

#[test]
fn blind_cut_from_an_offset_plane() {
    let mut e = Engine::new(OcctKernel);
    plate(&mut e);
    // Sketch on the top face (z = 10), pocket 4 deep going down.
    ok(&mut e, r#"{"cmd":"add","feature":{"id":"s2","type":"sketch","plane":{"offset":{"plane":"xy","distance":10}},"profiles":[{"outer":{"type":"rect","min":[10,10],"max":[30,20]}}]}}"#);
    let r = ok(&mut e, r#"{"cmd":"add","feature":{"id":"pocket","type":"extrude","sketch":"s2","op":"cut","reverse":true,"extent":{"type":"blind","distance":4}}}"#);
    assert!(close(r.state.body.unwrap().volume, 12000.0 - 20.0 * 10.0 * 4.0));
}

#[test]
fn profile_with_hole_and_symmetric_extent() {
    let mut e = Engine::new(OcctKernel);
    ok(&mut e, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xz","profiles":[{"outer":{"type":"circle","center":[0,0],"radius":10},"holes":[{"type":"circle","center":[0,0],"radius":6}]}]}}"#);
    let r = ok(&mut e, r#"{"cmd":"add","feature":{"id":"tube","type":"extrude","sketch":"s","extent":{"type":"symmetric","distance":20}}}"#);
    let body = r.state.body.unwrap();
    assert!(close(body.volume, PI * (100.0 - 36.0) * 20.0), "volume {}", body.volume);
    // The xz plane's normal is -Y, so a symmetric extrude spans y = -10..10.
    assert_eq!((body.bbox_min[1], body.bbox_max[1]), (-10.0, 10.0));
}

#[test]
fn path_with_lines_and_arcs() {
    let mut e = Engine::new(OcctKernel);
    // A 20 x 10 slot shape with r = 5 round ends.
    ok(&mut e, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"path","start":[0,0],"segments":[
        {"type":"line","to":[20,0]},{"type":"arc","via":[25,5],"to":[20,10]},{"type":"line","to":[0,10]},{"type":"arc","via":[-5,5],"to":[0,0]}]}}]}}"#);
    let r = ok(&mut e, r#"{"cmd":"add","feature":{"id":"x","type":"extrude","sketch":"s","extent":{"type":"blind","distance":5}}}"#);
    assert!(close(r.state.body.unwrap().volume, (200.0 + PI * 25.0) * 5.0));
}

#[test]
fn closed_spline_profile_extrudes() {
    let mut e = Engine::new(OcctKernel);
    ok(&mut e, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"spline","points":[[10,0],[0,12],[-10,0],[0,-6]]}}]}}"#);
    let r = ok(&mut e, r#"{"cmd":"add","feature":{"id":"x","type":"extrude","sketch":"s","extent":{"type":"blind","distance":3}}}"#);
    let body = r.state.body.unwrap();
    assert!(body.volume > 100.0 && body.volume < 20.0 * 18.0 * 3.0 * 1.3, "volume {}", body.volume);
}

#[test]
fn failed_command_changes_nothing() {
    let mut e = Engine::new(OcctKernel);
    plate(&mut e);
    ok(&mut e, HOLE_SKETCH);
    let before = e.state();
    // The body is entirely above the xy plane, so cutting downward removes nothing.
    let r = send(&mut e, r#"{"cmd":"add","feature":{"id":"hole","type":"extrude","sketch":"s2","op":"cut","reverse":true,"extent":{"type":"through_all"}}}"#);
    assert!(!r.ok);
    let err = r.error.unwrap();
    assert_eq!(err.code, "no_effect");
    assert_eq!(err.feature.as_deref(), Some("hole"));
    assert!(err.hint.is_some());
    assert_eq!(e.state(), before);
    assert_eq!(e.features().len(), 3);
}

#[test]
fn validation_errors_are_structured() {
    let mut e = Engine::new(OcctKernel);
    let r = send(&mut e, r#"{"cmd":"add","feature":{"type":"extrude","sketch":"nope","extent":{"type":"blind","distance":5}}}"#);
    assert_eq!(r.error.unwrap().code, "bad_reference");
    plate(&mut e);
    let r = send(&mut e, r#"{"cmd":"add","feature":{"id":"pad","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[0,0],"radius":1}}]}}"#);
    assert_eq!(r.error.unwrap().code, "duplicate_id");
    let r = send(&mut e, r#"{"cmd":"delete","id":"s1"}"#);
    assert_eq!(r.error.unwrap().code, "bad_reference"); // still used by "pad"
    let r = send(&mut e, r#"{"cmd":"add","feature":{"type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[0,0],"radius":-1}}]}}"#);
    assert_eq!(r.error.unwrap().code, "invalid_profile");
}

#[test]
fn editing_a_late_feature_reuses_everything_before_it() {
    let mut e = Engine::new(OcctKernel);
    plate(&mut e);
    ok(&mut e, HOLE_SKETCH);
    ok(&mut e, r#"{"cmd":"add","feature":{"id":"hole","type":"extrude","sketch":"s2","op":"cut","extent":{"type":"through_all"}}}"#);

    // Change only the last feature: the three before it come from the cache.
    let r = ok(&mut e, r#"{"cmd":"update","feature":{"id":"hole","type":"extrude","sketch":"s2","op":"cut","extent":{"type":"blind","distance":4}}}"#);
    assert_eq!((r.state.rebuild.reused, r.state.rebuild.recomputed), (3, 1));
    assert!(close(r.state.body.unwrap().volume, 12000.0 - PI * 25.0 * 4.0));

    // Change the first sketch: everything after it has to be recomputed.
    let r = ok(&mut e, r#"{"cmd":"update","feature":{"id":"s1","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[50,30]}}]}}"#);
    assert_eq!((r.state.rebuild.reused, r.state.rebuild.recomputed), (0, 4));
    assert!(close(r.state.body.unwrap().volume, 15000.0 - PI * 25.0 * 4.0));
}

#[test]
fn undo_redo_and_suppress() {
    let mut e = Engine::new(OcctKernel);
    plate(&mut e);
    ok(&mut e, HOLE_SKETCH);
    ok(&mut e, r#"{"cmd":"add","feature":{"id":"hole","type":"extrude","sketch":"s2","op":"cut","extent":{"type":"through_all"}}}"#);
    let with_hole = e.state().body.unwrap().volume;

    let r = ok(&mut e, r#"{"cmd":"undo"}"#);
    assert!(close(r.state.body.unwrap().volume, 12000.0));
    assert!(r.state.can_redo);
    let r = ok(&mut e, r#"{"cmd":"redo"}"#);
    assert!(close(r.state.body.unwrap().volume, with_hole));

    let r = ok(&mut e, r#"{"cmd":"suppress","id":"hole","suppressed":true}"#);
    assert!(close(r.state.body.unwrap().volume, 12000.0));
    let r = ok(&mut e, r#"{"cmd":"suppress","id":"hole","suppressed":false}"#);
    assert!(close(r.state.body.unwrap().volume, with_hole));

    assert_eq!(send(&mut e, r#"{"cmd":"redo"}"#).error.unwrap().code, "nothing_to_redo");
}

#[test]
fn save_open_round_trip_and_state_lists_features() {
    let mut e = Engine::new(OcctKernel);
    plate(&mut e);
    let path = std::env::temp_dir().join(format!("sprocky-test-{}.json", std::process::id()));
    let path = path.to_str().unwrap().replace('\\', "/");
    ok(&mut e, &format!(r#"{{"cmd":"save","path":"{path}"}}"#));

    let mut fresh = Engine::new(OcctKernel);
    let r = ok(&mut fresh, &format!(r#"{{"cmd":"open","path":"{path}"}}"#));
    assert_eq!(r.features.as_ref().unwrap().len(), 2);
    assert_eq!(fresh.document(), e.document());
    assert!(close(r.state.body.unwrap().volume, 12000.0));
    // Ordinary commands stay compact: no feature list.
    assert!(ok(&mut fresh, r#"{"cmd":"undo"}"#).features.is_none());
    let _ = std::fs::remove_file(&path);
}
