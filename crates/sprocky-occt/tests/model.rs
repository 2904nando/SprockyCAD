//! End-to-end tests through the command layer, checked against analytic values.

use sprocky_core::{Command, Engine, FeatureKind, Response};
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

#[test]
fn constrained_sketch_is_solved_then_extruded() {
    let mut e = Engine::new(OcctKernel);
    // A roughly drawn rectangle with a circle inside, pinned down by constraints.
    let r = ok(&mut e, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","geometry":{
        "points":[{"id":1,"at":[1,-1]},{"id":2,"at":[37,2]},{"id":3,"at":[42,28]},{"id":4,"at":[-2,33]},{"id":5,"at":[18,13]}],
        "curves":[{"id":1,"type":"line","a":1,"b":2},{"id":2,"type":"line","a":2,"b":3},{"id":3,"type":"line","a":3,"b":4},{"id":4,"type":"line","a":4,"b":1},
                  {"id":5,"type":"circle","center":5,"radius":4}],
        "constraints":[{"id":1,"type":"coincident","a":1,"b":0},{"id":2,"type":"horizontal","line":1},{"id":3,"type":"vertical","line":2},
                       {"id":4,"type":"horizontal","line":3},{"id":5,"type":"vertical","line":4},
                       {"id":6,"type":"distance","a":1,"b":2,"value":40},{"id":7,"type":"distance","a":2,"b":3,"value":30},
                       {"id":8,"type":"diameter","circle":5,"value":10},
                       {"id":9,"type":"horizontal_distance","a":0,"b":5,"value":20},{"id":10,"type":"vertical_distance","a":0,"b":5,"value":15}]}}}"#);
    let report = r.sketch.expect("sketch report");
    assert_eq!(report.dof, 0, "{report:?}");
    let r = ok(&mut e, r#"{"cmd":"add","feature":{"id":"pad","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10}}}"#);
    let body = r.state.body.unwrap();
    assert!(close(body.volume, 40.0 * 30.0 * 10.0 - PI * 25.0 * 10.0), "volume {}", body.volume);
    assert_eq!(body.faces, 7);

    // Conflicting dimension: rejected, model unchanged.
    let r = send(&mut e, r#"{"cmd":"add","feature":{"id":"bad","type":"sketch","plane":"xy","geometry":{
        "points":[{"id":1,"at":[0,0]},{"id":2,"at":[10,0]}],"curves":[{"id":1,"type":"line","a":1,"b":2}],
        "constraints":[{"id":1,"type":"distance","a":1,"b":2,"value":10},{"id":2,"type":"distance","a":1,"b":2,"value":12}]}}}"#);
    assert_eq!(r.error.unwrap().code, "sketch_over_defined");
    assert_eq!(e.features().len(), 2);

    // An open outline is fine as a sketch, but cannot be extruded.
    ok(&mut e, r#"{"cmd":"add","feature":{"id":"open","type":"sketch","plane":"xy","geometry":{
        "points":[{"id":1,"at":[0,0]},{"id":2,"at":[10,0]}],"curves":[{"id":1,"type":"line","a":1,"b":2}]}}}"#);
    let r = send(&mut e, r#"{"cmd":"add","feature":{"type":"extrude","sketch":"open","extent":{"type":"blind","distance":5}}}"#);
    assert_eq!(r.error.unwrap().code, "no_profile");
}

#[test]
fn tessellation_for_display() {
    let mut e = Engine::new(OcctKernel);
    plate(&mut e);
    let mesh = e.render_mesh(0.05).unwrap().unwrap();
    assert_eq!(mesh.indices.len(), 12 * 3); // a box is 12 triangles
    assert_eq!(mesh.positions.len(), mesh.normals.len());
    assert!(mesh.triangle_faces.len() == 12 && mesh.triangle_faces.iter().all(|f| *f < 6));
    assert_eq!(mesh.edges.len(), 12 * 2); // 12 straight edges
}

#[test]
fn extrude_up_to_a_face_and_round_edges() {
    let mut engine = Engine::new(OcctKernel);
    let run = |engine: &mut Engine<OcctKernel>, json: &str| engine.apply(serde_json::from_str(json).unwrap());
    // A 60 x 40 x 12 plate.
    assert!(run(&mut engine, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]}}]}}"#).ok);
    let plate = run(&mut engine, r#"{"cmd":"add","feature":{"id":"plate","type":"extrude","sketch":"s","extent":{"type":"blind","distance":12}}}"#);
    let volume = plate.state.body.unwrap().volume;
    assert!((volume - 28800.0).abs() < 1e-6);

    // A pocket sketched on the top face, cut down to 3 mm above the bottom: 9 deep, found without a direction.
    assert!(run(&mut engine, r#"{"cmd":"add","feature":{"id":"s2","type":"sketch","plane":{"custom":{"origin":[0,0,12],"x_axis":[1,0,0],"normal":[0,0,1]}},"profiles":[{"outer":{"type":"rect","min":[10,10],"max":[30,30]}}]}}"#).ok);
    let pocket = run(&mut engine, r#"{"cmd":"add","feature":{"id":"pocket","type":"extrude","sketch":"s2","op":"cut","extent":{"type":"up_to","point":[0,0,3],"normal":[0,0,1]}}}"#);
    assert!(pocket.ok, "{:?}", pocket.error);
    assert!((pocket.state.body.unwrap().volume - (volume - 20.0 * 20.0 * 9.0)).abs() < 1e-6);

    // A boss from the front plane up to a tilted plane: a wedge-topped block, between 14 and 18 high.
    assert!(run(&mut engine, r#"{"cmd":"add","feature":{"id":"s3","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[40,10],"max":[50,30]}}]}}"#).ok);
    let boss = run(&mut engine, r#"{"cmd":"add","feature":{"id":"boss","type":"extrude","sketch":"s3","extent":{"type":"up_to","point":[45,0,16],"normal":[0.4,0,1]}}}"#);
    assert!(boss.ok, "{:?}", boss.error);
    let body = boss.state.body.unwrap();
    assert!((body.bbox_max[2] - 18.0).abs() < 1e-6, "{:?}", body.bbox_max);
    assert!((body.volume - (volume - 3600.0 + 10.0 * 20.0 * 4.0)).abs() < 1e-6, "the average height above the plate is 4");

    // A face square to the sketch can never be reached.
    let never = run(&mut engine, r#"{"cmd":"add","feature":{"type":"extrude","sketch":"s3","extent":{"type":"up_to","point":[60,0,0],"normal":[1,0,0]}}}"#);
    assert_eq!(never.error.unwrap().code, "no_effect");

    // Round the four upright corners of the plate: each is named by a point on it.
    let before = engine.state().body.unwrap();
    let fillet = run(&mut engine, r#"{"cmd":"add","feature":{"id":"round","type":"fillet","radius":5,"edges":[[0,0,6],[60,0,6],[60,40,2],[0,40,11]]}}"#);
    assert!(fillet.ok, "{:?}", fillet.error);
    let after = fillet.state.body.unwrap();
    let removed = 4.0 * (25.0 - std::f64::consts::PI * 25.0 / 4.0) * 12.0;
    assert!((before.volume - after.volume - removed).abs() < 1e-3, "{} {}", before.volume - after.volume, removed);
    assert_eq!(after.faces, before.faces + 4);

    // Bevel the top edge of the pocket; a point that is on no edge is refused and changes nothing.
    let chamfer = run(&mut engine, r#"{"cmd":"add","feature":{"id":"bevel","type":"chamfer","distance":1,"edges":[[20,10,12]]}}"#);
    assert!(chamfer.ok, "{:?}", chamfer.error);
    assert!((after.volume - chamfer.state.body.unwrap().volume - 0.5 * 20.0).abs() < 1e-6);
    let missing = run(&mut engine, r#"{"cmd":"add","feature":{"type":"fillet","radius":1,"edges":[[20,20,6]]}}"#);
    assert_eq!(missing.error.unwrap().code, "edge_not_found");
    let too_big = run(&mut engine, r#"{"cmd":"add","feature":{"type":"fillet","radius":500,"edges":[[30,0,0]]}}"#);
    assert_eq!(too_big.error.unwrap().code, "fillet_failed");
    assert_eq!(engine.features().len(), 8);

    // Edges come back numbered, for picking them on screen.
    let mesh = engine.render_mesh(0.1).unwrap().unwrap();
    assert_eq!(mesh.edge_ids.len() * 2, mesh.edges.len());
    assert!(mesh.edge_ids.iter().max().unwrap() + 1 >= 20);
}

#[test]
fn revolve_and_shell() {
    let mut engine = Engine::new(OcctKernel);
    // A 10 x 20 rectangle, 5 away from a centerline along Y: a full turn makes a tube.
    let sketch = r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","geometry":{
        "points":[{"id":1,"at":[5,0]},{"id":2,"at":[15,0]},{"id":3,"at":[15,20]},{"id":4,"at":[5,20]},{"id":5,"at":[0,30]}],
        "curves":[{"id":1,"type":"line","a":1,"b":2},{"id":2,"type":"line","a":2,"b":3},{"id":3,"type":"line","a":3,"b":4},{"id":4,"type":"line","a":4,"b":1},
                  {"id":5,"type":"line","a":0,"b":5,"construction":true}]}}}"#;
    ok(&mut engine, sketch);
    let tube = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"tube","type":"revolve","sketch":"s"}}"#);
    let body = tube.state.body.unwrap();
    assert!((body.volume - PI * (225.0 - 25.0) * 20.0).abs() < 1e-6, "{}", body.volume);
    // A quarter turn about an explicit axis gives a quarter of it.
    let quarter = ok(&mut engine, r#"{"cmd":"update","feature":{"id":"tube","type":"revolve","sketch":"s","angle":90,"axis":[[0,0],[0,1]]}}"#);
    assert!((quarter.state.body.unwrap().volume - PI * 200.0 * 20.0 / 4.0).abs() < 1e-6);
    let bad = send(&mut engine, r#"{"cmd":"update","feature":{"id":"tube","type":"revolve","sketch":"s","angle":400}}"#);
    assert_eq!(bad.error.unwrap().code, "invalid_extent");

    // A 40 x 30 x 20 box hollowed with 2 mm walls and the top open: a tray.
    let mut engine = Engine::new(OcctKernel);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[40,30]}}]}}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"box","type":"extrude","sketch":"s","extent":{"type":"blind","distance":20}}}"#);
    let tray = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"tray","type":"shell","thickness":2,"open":[[20,15,20]]}}"#);
    let body = tray.state.body.unwrap();
    assert!((body.volume - (40.0 * 30.0 * 20.0 - 36.0 * 26.0 * 18.0)).abs() < 1e-6, "{}", body.volume);
    assert_eq!(body.bbox_max, [40.0, 30.0, 20.0], "the outside keeps its size");
    let missing = send(&mut engine, r#"{"cmd":"add","feature":{"type":"shell","thickness":1,"open":[[20,15,10]]}}"#);
    assert_eq!(missing.error.unwrap().code, "face_not_found");
}

#[test]
fn patterns_mirror_sweep_and_loft() {
    let mut engine = Engine::new(OcctKernel);
    // A 100 x 60 x 10 plate with one 6 mm hole near a corner and one boss.
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[-50,-30],"max":[50,30]}}]}}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"plate","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10}}}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"sh","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[-40,-20],"radius":3}}]}}"#);
    let one = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"hole","type":"extrude","sketch":"sh","op":"cut","extent":{"type":"through_all"}}}"#).state.body.unwrap().volume;
    let hole = PI * 9.0 * 10.0;
    assert!((one - (60000.0 - hole)).abs() < 1e-6);
    // Five holes in a row, then that row is not repeated but the seed is mirrored to the far side.
    let row = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"row","type":"linear_pattern","feature":"hole","direction":[1,0,0],"spacing":20,"count":5}}"#).state.body.unwrap();
    assert!((row.volume - (60000.0 - 5.0 * hole)).abs() < 1e-6, "{}", row.volume);
    let mirrored = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"far","type":"mirror","feature":"hole","point":[0,0,0],"normal":[0,1,0]}}"#).state.body.unwrap();
    assert!((mirrored.volume - (60000.0 - 6.0 * hole)).abs() < 1e-6);
    // A boss repeated four times around the Z axis.
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"sb","type":"sketch","plane":{"offset":{"plane":"xy","distance":10}},"profiles":[{"outer":{"type":"circle","center":[15,0],"radius":4}}]}}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"boss","type":"extrude","sketch":"sb","extent":{"type":"blind","distance":5}}}"#);
    let ring = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"ring","type":"circular_pattern","feature":"boss","origin":[0,0,0],"axis":[0,0,1],"count":4}}"#).state.body.unwrap();
    assert!((ring.volume - (60000.0 - 6.0 * hole + 4.0 * PI * 16.0 * 5.0)).abs() < 1e-6, "{}", ring.volume);
    assert!((ring.bbox_max[1] - 30.0).abs() < 1e-6 && (ring.bbox_max[2] - 15.0).abs() < 1e-6);
    // Changing the seed changes every copy.
    let wider = ok(&mut engine, r#"{"cmd":"update","feature":{"id":"sh","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[-40,-20],"radius":4}}]}}"#).state.body.unwrap();
    assert!((ring.volume - wider.volume - 6.0 * PI * 7.0 * 10.0).abs() < 1e-6);
    let bad = send(&mut engine, r#"{"cmd":"add","feature":{"type":"linear_pattern","feature":"s","direction":[1,0,0],"spacing":5,"count":3}}"#);
    assert_eq!(bad.error.unwrap().code, "bad_reference");

    // Sweep: a 4 x 4 square on the Right plane along an L-shaped path with a rounded corner on the Front plane.
    let mut engine = Engine::new(OcctKernel);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"path","type":"sketch","plane":"xy","geometry":{
        "points":[{"id":1,"at":[30,0]},{"id":2,"at":[40,10]},{"id":3,"at":[40,40]},{"id":4,"at":[30,10]}],
        "curves":[{"id":1,"type":"line","a":0,"b":1},{"id":2,"type":"arc","center":4,"start":1,"end":2},{"id":3,"type":"line","a":2,"b":3}]}}}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"shape","type":"sketch","plane":"yz","profiles":[{"outer":{"type":"rect","min":[-2,-2],"max":[2,2]}}]}}"#);
    let swept = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"rail","type":"sweep","profile":"shape","path":"path"}}"#).state.body.unwrap();
    let length = 30.0 + PI * 10.0 / 2.0 + 30.0;
    assert!((swept.volume - 16.0 * length).abs() < 0.05, "{} vs {}", swept.volume, 16.0 * length);

    // Loft: a 20 x 20 square up to a 10 x 10 square 30 above it, with flat sides: a frustum.
    let mut engine = Engine::new(OcctKernel);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"a","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[-10,-10],"max":[10,10]}}]}}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"b","type":"sketch","plane":{"offset":{"plane":"xy","distance":30}},"profiles":[{"outer":{"type":"rect","min":[-5,-5],"max":[5,5]}}]}}"#);
    let loft = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"horn","type":"loft","sketches":["a","b"],"ruled":true}}"#).state.body.unwrap();
    assert!((loft.volume - 30.0 / 3.0 * (400.0 + 100.0 + 200.0)).abs() < 1e-6, "{}", loft.volume);
}

#[test]
fn drawn_splines_and_ellipses_extrude() {
    let mut engine = Engine::new(OcctKernel);
    // A leaf: a line closed by a spline through two points.
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","geometry":{
        "points":[{"id":3,"at":[40,0]},{"id":4,"at":[80,0]},{"id":5,"at":[68,12]},{"id":6,"at":[52,12]}],
        "curves":[{"id":2,"type":"line","a":3,"b":4},{"id":3,"type":"spline","points":[4,5,6,3]}]}}}"#);
    let leaf = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10}}}"#).state.body.unwrap();
    // A little fuller than the trapezoid through its points (40 wide at the base, 16 at 12 up).
    assert!(leaf.volume > 0.5 * (40.0 + 16.0) * 12.0 * 10.0 && leaf.volume < 40.0 * 15.0 * 10.0, "{}", leaf.volume);
    assert!(leaf.bbox_max[1] > 12.0 && leaf.bbox_max[1] < 15.0, "{:?}", leaf.bbox_max);
    let ellipse = PI * 15.0 * 6.0 * 10.0;
    // The ellipse alone, to check its size against the formula.
    ok(&mut engine, r#"{"cmd":"clear"}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","geometry":{
        "points":[{"id":1,"at":[15,0]},{"id":2,"at":[0,6]}],"curves":[{"id":1,"type":"ellipse","center":0,"major":1,"minor":2}]}}}"#);
    let alone = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10}}}"#).state.body.unwrap();
    // Checked against a fine triangulation, so good to about a part in a thousand.
    assert!((alone.volume - ellipse).abs() / ellipse < 1.5e-3, "{} vs {ellipse}", alone.volume);
    assert!(alone.center_of_mass[0].abs() < 0.01 && (alone.bbox_max[0] - 15.0).abs() < 0.01 && (alone.bbox_max[1] - 6.0).abs() < 0.01);
}

#[test]
fn fillet_takes_edges_on_opposite_faces_together() {
    // A 20 mm cube; round all four top edges and all four bottom edges in one feature.
    let mut engine = Engine::new(OcctKernel);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[20,20]}}]}}"#);
    let cube = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"cube","type":"extrude","sketch":"s","extent":{"type":"blind","distance":20}}}"#).state.body.unwrap();
    let top = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"round","type":"fillet","radius":2,"edges":[[10,0,20],[20,10,20],[10,20,20],[0,10,20]]}}"#).state.body.unwrap();
    let both = ok(&mut engine, r#"{"cmd":"update","feature":{"id":"round","type":"fillet","radius":2,"edges":[[10,0,20],[20,10,20],[10,20,20],[0,10,20],[10,0,0],[20,10,0],[10,20,0],[0,10,0]]}}"#).state.body.unwrap();
    let removed_top = cube.volume - top.volume;
    assert!(removed_top > 1.0);
    assert!((cube.volume - both.volume - 2.0 * removed_top).abs() < 1e-6, "top only removes {removed_top}, both remove {}", cube.volume - both.volume);
    assert_eq!(both.faces, top.faces + (top.faces - cube.faces));
    // The same for a shell opened at the top and the bottom: a tube.
    ok(&mut engine, r#"{"cmd":"delete","id":"round"}"#);
    let tube = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"tube","type":"shell","thickness":2,"open":[[10,10,20],[10,10,0]]}}"#).state.body.unwrap();
    assert!((tube.volume - (8000.0 - 16.0 * 16.0 * 20.0)).abs() < 1e-6, "{}", tube.volume);
}

#[test]
fn holes_are_drilled_plain_counterbored_and_countersunk() {
    let mut engine = Engine::new(OcctKernel);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]}}]}}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"plate","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10},"op":"add"}}"#);
    let top = r#"{"offset":{"plane":"xy","distance":10}}"#;
    // Two plain 6 mm holes right through, drilled down from the top face.
    let r = ok(&mut engine, &format!(r#"{{"cmd":"add","feature":{{"id":"through","type":"hole","plane":{top},"centers":[[10,10],[50,10]],"diameter":6}}}}"#));
    let plain = 24000.0 - 2.0 * PI * 9.0 * 10.0;
    assert!((r.state.body.unwrap().volume - plain).abs() < 0.5);
    // A blind one, 4 deep.
    let r = ok(&mut engine, &format!(r#"{{"cmd":"add","feature":{{"id":"blind","type":"hole","plane":{top},"centers":[[30,10]],"diameter":8,"depth":4}}}}"#));
    let blind = plain - PI * 16.0 * 4.0;
    assert!((r.state.body.unwrap().volume - blind).abs() < 0.5);
    // A counterbore: 5 mm through, opened to 10 mm for the top 3 mm.
    let r = ok(&mut engine, &format!(r#"{{"cmd":"add","feature":{{"id":"cbore","type":"hole","plane":{top},"centers":[[10,30]],"diameter":5,"counterbore":{{"diameter":10,"depth":3}}}}}}"#));
    let cbore = blind - PI * 6.25 * 10.0 - PI * (25.0 - 6.25) * 3.0;
    assert!((r.state.body.unwrap().volume - cbore).abs() < 0.5);
    // A 90° countersink from 5 to 10 mm: a cone frustum 2.5 deep on top of the 5 mm hole.
    let r = ok(&mut engine, &format!(r#"{{"cmd":"add","feature":{{"id":"csink","type":"hole","plane":{top},"centers":[[50,30]],"diameter":5,"countersink":{{"diameter":10}}}}}}"#));
    let frustum = PI * 2.5 / 3.0 * (25.0 + 12.5 + 6.25);
    let csink = cbore - PI * 6.25 * 10.0 - (frustum - PI * 6.25 * 2.5);
    let body = r.state.body.unwrap();
    assert!((body.volume - csink).abs() < 0.5, "{} vs {csink}", body.volume);
    assert_eq!((body.bbox_min, body.bbox_max), ([0.0, 0.0, 0.0], [60.0, 40.0, 10.0]), "nothing sticks out");

    // Nonsense is refused with a reason.
    let bad = send(&mut engine, &format!(r#"{{"cmd":"add","feature":{{"id":"bad","type":"hole","plane":{top},"centers":[[30,30]],"diameter":5,"counterbore":{{"diameter":4,"depth":3}}}}}}"#));
    assert_eq!(bad.error.unwrap().code, "invalid_hole");
}

#[test]
fn fillets_and_shells_follow_their_edges_and_faces_when_the_part_changes() {
    let mut engine = Engine::new(OcctKernel);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]}}]}}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"plate","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10},"op":"add"}}"#);
    // Round one upright corner, named by a point on its edge.
    let r = ok(&mut engine, r#"{"cmd":"add","feature":{"id":"round","type":"fillet","edges":[[60,0,5]],"radius":4}}"#);
    let corner = (16.0 - PI * 4.0) * 10.0;
    assert!((r.state.body.unwrap().volume - (24000.0 - corner)).abs() < 0.5);

    // Make the plate 80 long. The corner has moved 20 mm; the fillet goes with it.
    let r = ok(&mut engine, r#"{"cmd":"update","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[80,40]}}]}}"#);
    assert!((r.state.body.unwrap().volume - (32000.0 - corner)).abs() < 0.5);
    assert_eq!(r.state.rebuild.reattached, 1);
    let FeatureKind::Fillet { edges, .. } = &engine.features()[2].kind else { panic!() };
    assert!((edges[0][0] - 80.0).abs() < 1e-6 && edges[0][1].abs() < 1e-6, "the reference now names the edge where it is: {edges:?}");
    // Having moved once, it is found directly from then on.
    let r = ok(&mut engine, r#"{"cmd":"update","feature":{"id":"round","type":"fillet","edges":[[80,0,5]],"radius":5}}"#);
    assert_eq!(r.state.rebuild.reattached, 0);
    // Undo puts back both the size and where the fillet pointed.
    ok(&mut engine, r#"{"cmd":"undo"}"#);
    ok(&mut engine, r#"{"cmd":"undo"}"#);
    let FeatureKind::Fillet { edges, .. } = &engine.features()[2].kind else { panic!() };
    assert_eq!(edges[0], [60.0, 0.0, 5.0]);

    // A shell open at the top keeps its opening when the plate gets thicker.
    ok(&mut engine, r#"{"cmd":"delete","id":"round"}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"hollow","type":"shell","thickness":2,"open":[[30,20,10]]}}"#);
    let r = ok(&mut engine, r#"{"cmd":"update","feature":{"id":"plate","type":"extrude","sketch":"s","extent":{"type":"blind","distance":14},"op":"add"}}"#);
    assert!((r.state.body.unwrap().volume - (60.0 * 40.0 * 14.0 - 56.0 * 36.0 * 12.0)).abs() < 0.5);
    assert_eq!(r.state.rebuild.reattached, 1);

    // When it is not clear which edge was meant, nothing is guessed: after this change four upright
    // corners are all the same distance from where the edge was.
    ok(&mut engine, r#"{"cmd":"delete","id":"hollow"}"#);
    ok(&mut engine, r#"{"cmd":"add","feature":{"id":"side","type":"fillet","edges":[[60,0,7]],"radius":1}}"#);
    let unclear = send(&mut engine, r#"{"cmd":"update","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[50,-10],"max":[70,10]}}]}}"#);
    assert_eq!(unclear.error.as_ref().map(|e| e.code.as_str()), Some("edge_not_found"), "{unclear:?}");
    assert_eq!(engine.features().len(), 3, "and the part is left as it was");
}

#[test]
fn a_picture_can_be_taken_from_any_direction() {
    let mut engine = Engine::new(OcctKernel);
    plate(&mut engine);
    let file = std::env::temp_dir().join(format!("sprocky-picture-test-{}.png", std::process::id()));
    let path = file.to_string_lossy().replace('\\', "/");
    // Straight along each axis (the front view is along z, the top view along y), from nowhere at all, and the usual view.
    for view in ["[0,0,1]", "[0,0,-1]", "[0,1,0]", "[0,-1,0]", "[1,0,0]", "[0,0,0]", "[1,1,1]", "null"] {
        let r = send(&mut engine, &format!(r#"{{"cmd":"snapshot","path":"{path}","view":{view},"size":[200,150]}}"#));
        assert!(r.ok, "from {view}: {:?}", r.error);
        assert!(std::fs::metadata(&file).unwrap().len() > 200, "from {view}");
    }
    let _ = std::fs::remove_file(file);
}

#[test]
fn a_bug_under_a_command_is_an_error_and_the_model_is_as_it_was() {
    sprocky_core::crash::install();
    let mut engine = Engine::new(OcctKernel);
    plate(&mut engine);
    let before = engine.features().len();
    // The next command fails the way a bug in the program or the kernel would.
    sprocky_core::crash::trip();
    let r = send(&mut engine, r#"{"cmd":"add","feature":{"id":"round","type":"fillet","edges":[[60,0,5]],"radius":5}}"#);
    let error = r.error.expect("an error, not the end of the program");
    assert_eq!(error.code, "internal_error");
    assert!(error.message.contains("left the model as it was") && error.message.contains("deliberate failure"), "{}", error.message);
    // It is kept, with where it happened, for the app to show and offer to report.
    let caught = sprocky_core::crash::reported();
    assert!(caught.len() == 1 && caught[0].place.contains("crash.rs"), "{caught:?}");
    // Nothing was changed, and the same command now goes through.
    assert_eq!(engine.features().len(), before);
    assert!(r.state.body.is_some());
    let again = send(&mut engine, r#"{"cmd":"add","feature":{"id":"round","type":"fillet","edges":[[60,0,5]],"radius":5}}"#);
    assert_ne!(again.error.map(|e| e.code), Some("internal_error".into()), "the failure was that once");
    ok(&mut engine, r#"{"cmd":"state"}"#);
    assert!(sprocky_core::crash::reported().is_empty());
}
