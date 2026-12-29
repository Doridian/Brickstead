use super::*;

#[test]
fn special_pieces_are_well_formed() {
    for s in all() {
        for f in &s.faces {
            for v in f.corners {
                assert!(
                    v.cmpge(s.bounds.min).all() && v.cmple(s.bounds.max).all(),
                    "{}: {v} outside {:?}",
                    s.name,
                    s.bounds
                );
            }
            let [a, b, c, _] = f.corners;
            assert_ne!(
                (b - a).cross(c - a),
                IVec3::ZERO,
                "{}: degenerate {f:?}",
                s.name
            );
        }
        for c in &s.connectors {
            let on_solid = s
                .solid
                .iter()
                .any(|b| c.pos.cmpge(b.min).all() && c.pos.cmple(b.max).all());
            let on_box = s
                .boxes
                .iter()
                .any(|b| c.pos.cmpge(b.min).all() && c.pos.cmple(b.max).all());
            assert!(
                on_solid || ((s.faces.is_empty() || s.solid.is_empty()) && on_box),
                "{}: {c:?}",
                s.name
            );
        }
        // (Meshing asks for a colour for each.)
        let coloured = s.paint.as_ref().map_or(usize::MAX, |p| p.boxes.len());
        assert!(coloured >= s.solid.len(), "{}", s.name);
        for b in &s.solid {
            assert!(
                s.boxes
                    .iter()
                    .any(|o| b.min.cmpge(o.min).all() && b.max.cmple(o.max).all()),
                "{}: solid {b:?} outside its boxes",
                s.name
            );
        }
    }
}

/// A piece only hides what it covers: a fern's little boss not the
/// ground its fronds hang over, a round brick what's right under it.
#[test]
fn pieces_know_where_they_leave_gaps() {
    let reg = crate::shape::ShapeRegistry::builtin();
    let gaps = |name: &str| {
        let s = reg.get(reg.by_name(name).unwrap()).unwrap();
        Dir::ALL.map(|d| s.gaps >> d as u8 & 1 != 0)
    };
    let below = Dir::NegY as usize;
    assert!(gaps("fern")[below]);
    assert!(gaps("cone_4x4")[below]);
    assert!(!gaps("round_brick_2x2")[below]);
    assert!(!gaps("trunk_2x2")[below]);
    assert_eq!(gaps("brick_2x4"), [false; 6]);
}
