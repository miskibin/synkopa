use super::*;

#[test]
fn the_schema_marker_range_follows_the_engine_cap() {
    // the marker help advertised the old 0..2048 cap while validate_marker already
    // accepted the raised TOTAL_BEATS — the schema must derive the range, not pin it
    let s = schema().to_string();
    let want = format!("0..{}", wave_engine::TOTAL_BEATS);
    assert!(s.contains(&want), "the schema's marker range must follow TOTAL_BEATS (want `{want}` in the markers help)");
}
