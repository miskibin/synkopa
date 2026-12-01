//! The song key takes every scale the picker offers (ids 0..=11), and nothing past them.

use std::sync::Arc;

use wave_engine::*;

#[test]
fn set_key_takes_every_scale_and_refuses_unknown_ones() {
    let e = Engine::new(Project::routed(), Arc::new(NoPlugins));
    for scale in 0..=pitch::LAST_SCALE {
        e.apply(&[ops::Op::SetKey { key: Some(2), scale }], false, None).unwrap();
        assert_eq!(e.project().scale, scale);
    }
    assert!(e.apply(&[ops::Op::SetKey { key: Some(2), scale: pitch::LAST_SCALE + 1 }], false, None).is_err());
    assert_eq!(e.project().scale, pitch::LAST_SCALE, "a refused op changes nothing");
    // the key is read in a mode by its third: Dorian and Blues are minor, Lydian and Mixolydian major
    assert_eq!(project_key::mode_of(7), Some(true));
    assert_eq!(project_key::mode_of(6), Some(true));
    assert_eq!(project_key::mode_of(10), Some(false));
    assert_eq!(project_key::mode_of(11), Some(false));
    assert_eq!(project_key::mode_of(0), None);
}
