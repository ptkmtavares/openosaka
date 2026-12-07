use openosaka_sim::predicate::circle_waypoint_pc24;

#[test]
fn circle_route_keeps_original_crossing_boundaries() {
    let crossing = circle_waypoint_pc24([-200.0, 0.0, 20.0], [200.0, 0.0, 20.0], [0.0; 3], 80.0).unwrap();
    assert_eq!(crossing[0], 0.0);
    assert_eq!(crossing[1], 0.0);
    assert_eq!(crossing[2].to_bits(), 96.0f32.to_bits());
    for (start, end) in [
        ([-200.0, 0.0, 80.0], [200.0, 0.0, 80.0]),
        ([-40.0, 0.0, 20.0], [200.0, 0.0, 20.0]),
        ([-200.0, 0.0, 20.0], [40.0, 0.0, 20.0]),
        ([-80.0, 0.0, 0.0], [200.0, 0.0, 0.0]),
        ([100.0, 0.0, 0.0], [100.5, 0.0, 0.0]),
    ] {
        assert_eq!(circle_waypoint_pc24(start, end, [0.0; 3], 80.0), None, "start={start:?} end={end:?}");
    }
}

#[test]
fn exact_diameters_use_the_perpendicular_side() {
    for (start, target, center, radius, expected) in [
        ([0.0, 0.0, -200.0], [0.0, 0.0, 200.0], [0.0; 3], 80.0, [-96.0, 0.0, 0.0]),
        ([-360.0, 0.0, -45.0], [-160.0, 0.0, -45.0], [-260.0, 0.0, -45.0], 40.0, [-260.0, 0.0, 3.0]),
        (
            [-114.0, 0.0, -230.0],
            [126.0, 0.0, -230.0],
            [6.0, 0.0, -230.0],
            95.0,
            [6.0, 0.0, f32::from_bits(0xc2e7_ffff)],
        ),
    ] {
        let point = circle_waypoint_pc24(start, target, center, radius).unwrap();
        assert!(point.into_iter().all(f32::is_finite), "start={start:?} target={target:?}");
        assert_eq!(point, expected, "start={start:?} target={target:?}");
    }
}

#[test]
fn near_diameter_retains_source_inflation_without_an_epsilon_branch() {
    for z in [f32::from_bits(0x3580_0000), -f32::from_bits(0x3580_0000)] {
        let point = circle_waypoint_pc24([-200.0, 0.0, z], [200.0, 0.0, z], [0.0; 3], 80.0).unwrap();
        assert_eq!(point.map(f32::to_bits), [0, 0, if z > 0.0 { 0x42c0_0000 } else { 0xc2c0_0000 }]);
    }
}
