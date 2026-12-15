use bayleaf_core::math::{DMat4, DVec3};

use super::{Curve, Fit, MAX_POINTS, MAX_ROLL, Point, SplineError, aligned_handles, bend, corner_handles, smooth_handles};

/// Bezier handles that bend a quarter of a circle closely: this share of the radius.
const ROUND: f64 = 0.552_284_75;

fn line(from: DVec3, to: DVec3) -> Curve {
    let along = (to - from) / 3.0;
    Curve::new(
        vec![
            Point { position: from, in_handle: -along, out_handle: along, roll: 0.0 },
            Point { position: to, in_handle: -along, out_handle: along, roll: 0.0 },
        ],
        false,
    )
    .unwrap()
}

/// A circle of radius `r` on the XZ plane, as four points.
fn circle(r: f64) -> Curve {
    let points = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)]
        .into_iter()
        .map(|(x, z)| {
            let at = DVec3::new(x, 0.0, z) * r;
            // Counter-clockwise seen from above: the way round is (-z, x).
            let along = DVec3::new(-z, 0.0, x) * r * ROUND;
            Point { position: at, in_handle: -along, out_handle: along, roll: 0.0 }
        })
        .collect();
    Curve::new(points, true).unwrap()
}

#[test]
fn a_straight_curve_is_as_long_as_its_ends_are_apart_and_halfway_is_the_middle() {
    let curve = line(DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0));
    assert!((curve.length() - 10.0).abs() < 1e-6, "{}", curve.length());
    let middle = curve.sample(5.0).unwrap();
    assert!(middle.position.distance(DVec3::new(5.0, 0.0, 0.0)) < 1e-6, "{middle:?}");
    assert!(middle.direction.distance(DVec3::X) < 1e-9);
    assert!(curve.sample_fraction(0.5).unwrap().position.distance(middle.position) < 1e-9);
}

#[test]
fn equal_distances_are_equal_lengths_of_curve_even_where_the_handles_crowd_the_points() {
    // Uneven handles make the curve's parameter run fast at one end and slow at the other.
    let curve = Curve::new(
        vec![
            Point { position: DVec3::ZERO, in_handle: DVec3::ZERO, out_handle: DVec3::new(0.5, 0.0, 0.0), roll: 0.0 },
            Point { position: DVec3::new(10.0, 0.0, 0.0), in_handle: DVec3::new(-9.0, 0.0, 0.0), out_handle: DVec3::ZERO, roll: 0.0 },
        ],
        false,
    )
    .unwrap();
    let marks: Vec<f64> = (0..=10).map(|i| curve.sample(f64::from(i)).unwrap().position.x).collect();
    for pair in marks.windows(2) {
        assert!((pair[1] - pair[0] - 1.0).abs() < 1e-6, "a unit along is a unit of curve: {marks:?}");
    }
}

#[test]
fn a_circle_made_of_handles_is_about_as_long_as_its_circumference() {
    let r = 5.0;
    let curve = circle(r);
    let circumference = 2.0 * std::f64::consts::PI * r;
    assert!((curve.length() - circumference).abs() / circumference < 1e-3, "{} against {circumference}", curve.length());
    // Every place on it is about the radius from the middle.
    for i in 0..40 {
        let p = curve.sample(curve.length() * f64::from(i) / 40.0).unwrap().position;
        assert!((p.length() - r).abs() < r * 1e-3, "{p:?}");
    }
}

#[test]
fn a_closed_curve_goes_round_again_and_an_open_one_stops_at_its_ends() {
    let round = circle(2.0);
    let length = round.length();
    for d in [0.5, 3.0, 7.0] {
        let once = round.sample(d).unwrap().position;
        assert!(round.sample(d + length).unwrap().position.distance(once) < 1e-6, "one more time round is the same place");
        assert!(round.sample(d - length).unwrap().position.distance(once) < 1e-6, "and so is one time back");
    }
    let open = line(DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0));
    assert!(open.sample(100.0).unwrap().position.distance(DVec3::new(4.0, 0.0, 0.0)) < 1e-9, "past the end is the end");
    assert!(open.sample(-3.0).unwrap().position.distance(DVec3::ZERO) < 1e-9, "before the start is the start");
    let closing = Curve::new(open.points().to_vec(), true).unwrap();
    assert!(closing.length() > open.length() * 1.9, "closing it adds the way back");
}

#[test]
fn up_stands_square_to_the_direction_and_leans_up_even_on_a_climb_and_straight_up() {
    let climb = Curve::new(
        vec![
            Point { position: DVec3::ZERO, in_handle: DVec3::ZERO, out_handle: DVec3::new(3.0, 0.0, 0.0), roll: 0.0 },
            Point { position: DVec3::new(6.0, 6.0, 6.0), in_handle: DVec3::new(0.0, -3.0, -3.0), out_handle: DVec3::new(0.0, 3.0, 0.0), roll: 0.0 },
            // Straight up for a while.
            Point { position: DVec3::new(6.0, 20.0, 6.0), in_handle: DVec3::new(0.0, -3.0, 0.0), out_handle: DVec3::ZERO, roll: 0.0 },
        ],
        false,
    )
    .unwrap();
    let mut before: Option<DVec3> = None;
    for i in 0..=100 {
        let s = climb.sample(climb.length() * f64::from(i) / 100.0).unwrap();
        assert!(s.up.is_finite() && (s.up.length() - 1.0).abs() < 1e-6, "{s:?}");
        assert!(s.up.dot(s.direction).abs() < 1e-6, "square to the direction: {s:?}");
        if s.direction.y.abs() < 0.9 {
            assert!(s.up.y > 0.0, "up leans up wherever the curve is not steep: {s:?}");
        }
        if let Some(b) = before {
            assert!(s.up.dot(b) > 0.5, "up never flips from one place to the next: {b:?} then {s:?}");
        }
        before = Some(s.up);
    }
}

#[test]
fn the_nearest_place_is_the_foot_of_the_perpendicular_and_says_how_far() {
    let curve = line(DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0));
    let near = curve.nearest(DVec3::new(3.3, 2.0, 0.0)).unwrap();
    assert!(near.sample.position.distance(DVec3::new(3.3, 0.0, 0.0)) < 1e-4, "{near:?}");
    assert!((near.sample.distance - 3.3).abs() < 1e-4);
    assert!((near.gap - 2.0).abs() < 1e-4);
    // Round a circle, from outside it: the place on the same ray from the middle.
    let round = circle(5.0);
    let near = round.nearest(DVec3::new(-8.0, 0.0, 8.0)).unwrap();
    let toward = DVec3::new(-1.0, 0.0, 1.0).normalize() * 5.0;
    assert!(near.sample.position.distance(toward) < 0.02, "{near:?}");
    // Beside the seam of a closed curve, where it starts and ends.
    let near = round.nearest(DVec3::new(9.0, 0.0, -0.3)).unwrap();
    assert!(near.sample.position.z < 0.0 && near.sample.position.x > 4.9, "{near:?}");
}

#[test]
fn spaced_places_are_a_spacing_apart_along_the_curve_and_stop_at_the_limit() {
    let curve = circle(3.0);
    let places = curve.spaced(0.0, 1.0, 1000);
    let expected = curve.length().floor() as usize + 1;
    assert!(places.len().abs_diff(expected) <= 1, "{} places on {}", places.len(), curve.length());
    for pair in places.windows(2) {
        assert!((pair[1].distance - pair[0].distance - 1.0).abs() < 1e-9);
    }
    assert!(places.last().unwrap().distance < curve.length(), "a closed curve does not place its start twice");
    assert_eq!(curve.spaced(0.0, 0.01, 7).len(), 7);
    assert!(curve.spaced(0.0, 0.0, 100).is_empty() && curve.spaced(0.0, -1.0, 100).is_empty() && curve.spaced(0.0, f64::NAN, 100).is_empty());
}

#[test]
fn a_placed_curve_is_the_curve_of_its_placed_points() {
    let curve = circle(2.0);
    let moved = curve.transformed(DMat4::from_scale_rotation_translation(DVec3::splat(3.0), Default::default(), DVec3::new(10.0, 0.0, 0.0))).unwrap();
    assert!((moved.length() - curve.length() * 3.0).abs() < 1e-6, "a curve three times as large is three times as long");
    let p = moved.sample(0.0).unwrap().position;
    assert!(p.distance(DVec3::new(16.0, 0.0, 0.0)) < 1e-9, "{p:?}");
}

#[test]
fn smooth_handles_lie_along_the_neighbours_line() {
    let (inward, outward) = smooth_handles(Some(DVec3::new(-3.0, 0.0, 0.0)), DVec3::ZERO, Some(DVec3::new(0.0, 0.0, 6.0)));
    assert!(inward.dot(outward) < 0.0 && inward.cross(outward).length() < 1e-9, "opposite ways along one line");
    assert!(outward.length() > inward.length(), "the farther neighbour gets the longer handle");
    let (i, o) = smooth_handles(None, DVec3::ZERO, Some(DVec3::new(3.0, 0.0, 0.0)));
    assert!(o.x > 0.0 && i.x < 0.0, "an end's handles point toward and away from its one neighbour");
}

#[test]
fn hostile_points_are_refused_and_hostile_questions_answer_nothing() {
    let nan = Point::new(DVec3::new(f64::NAN, 0.0, 0.0));
    assert_eq!(Curve::new(vec![Point::new(DVec3::ZERO), nan], false).unwrap_err(), SplineError::NotFinite(1));
    let wild = Point { position: DVec3::ZERO, in_handle: DVec3::ZERO, out_handle: DVec3::new(0.0, f64::INFINITY, 0.0), roll: 0.0 };
    assert_eq!(Curve::new(vec![wild], true).unwrap_err(), SplineError::NotFinite(0));
    let far = Point { position: DVec3::new(1.0e7, 0.0, 0.0), in_handle: DVec3::ZERO, out_handle: DVec3::new(1.0, 0.0, 0.0), roll: 0.0 };
    assert_eq!(Curve::new(vec![far], false).unwrap_err(), SplineError::TooFar(0));
    for roll in [f64::NAN, MAX_ROLL * 2.0] {
        let rolled = Point { roll, ..Point::new(DVec3::X) };
        assert_eq!(Curve::new(vec![Point::new(DVec3::ZERO), rolled], false).unwrap_err(), SplineError::BadRoll(1));
    }
    let many = vec![Point::new(DVec3::ZERO); MAX_POINTS + 1];
    assert!(matches!(Curve::new(many, false), Err(SplineError::TooManyPoints(_))));

    let curve = circle(1.0);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(curve.sample(bad).is_none(), "{bad}");
        assert!(curve.sample_fraction(bad).is_none(), "{bad}");
    }
    assert!(curve.nearest(DVec3::new(f64::NAN, 0.0, 0.0)).is_none());
    let empty = Curve::new(Vec::new(), true).unwrap();
    assert!(empty.sample(1.0).is_none() && empty.nearest(DVec3::ZERO).is_none() && empty.spaced(0.0, 1.0, 10).is_empty());
    // One point, or points all in one place: a curve of no length that still answers.
    let still = Curve::new(vec![Point::new(DVec3::ONE); 3], true).unwrap();
    assert_eq!(still.length(), 0.0);
    let s = still.sample(5.0).unwrap();
    assert!(s.position == DVec3::ONE && s.direction.is_finite() && s.up.is_finite(), "{s:?}");
}

#[test]
fn a_roll_turns_the_up_about_the_direction_eased_from_point_to_point() {
    let quarter = std::f64::consts::FRAC_PI_2;
    let along = DVec3::new(10.0 / 3.0, 0.0, 0.0);
    let points = vec![
        Point { position: DVec3::ZERO, in_handle: -along, out_handle: along, roll: 0.0 },
        Point { position: DVec3::new(10.0, 0.0, 0.0), in_handle: -along, out_handle: along, roll: quarter },
    ];
    let curve = Curve::new(points, false).unwrap();
    let (start, middle, end) = (curve.sample(0.0).unwrap(), curve.sample(5.0).unwrap(), curve.sample(10.0).unwrap());
    assert!(start.up.distance(DVec3::Y) < 1e-6, "no roll at the first point: {start:?}");
    // Running along +X, a quarter turn to the right leans the up to +Z.
    assert!(end.up.distance(DVec3::Z) < 1e-6, "a quarter turn at the last: {end:?}");
    let halfway = middle.up.angle_between(DVec3::Y);
    assert!((halfway - quarter / 2.0).abs() < 1e-3, "half of it halfway along: {halfway}");
    assert!(middle.up.dot(middle.direction).abs() < 1e-9, "still square to the direction");
    // The curve's shape and length are as without a roll.
    assert!((curve.length() - 10.0).abs() < 1e-6 && middle.position.distance(DVec3::new(5.0, 0.0, 0.0)) < 1e-6);
}

#[test]
fn corner_handles_make_straight_segments_and_aligned_ones_keep_their_lengths_on_one_line() {
    let (before, at, after) = (DVec3::new(-3.0, 0.0, 0.0), DVec3::ZERO, DVec3::new(0.0, 0.0, 6.0));
    let (i, o) = corner_handles(Some(before), at, Some(after));
    assert!(i.distance(DVec3::new(-1.0, 0.0, 0.0)) < 1e-12 && o.distance(DVec3::new(0.0, 0.0, 2.0)) < 1e-12, "a third of the way to each");
    let (first_in, first_out) = corner_handles(None, before, Some(at));
    let (last_in, last_out) = corner_handles(Some(before), at, None);
    let curve = Curve::new(
        vec![
            Point { position: before, in_handle: first_in, out_handle: first_out, roll: 0.0 },
            Point { position: at, in_handle: last_in, out_handle: last_out, roll: 0.0 },
        ],
        false,
    )
    .unwrap();
    assert!((curve.length() - 3.0).abs() < 1e-9, "two corners are joined by a straight line");
    assert_eq!((first_in, last_out), (DVec3::ZERO, DVec3::ZERO), "no neighbour, no handle");

    // Bent handles of lengths 1 and 2 come out on one line, opposite, each as long as before.
    let (i, o) = aligned_handles(DVec3::new(-1.0, 0.0, 0.0), DVec3::new(0.0, 0.0, 2.0), Some(before), at, Some(after));
    assert!((i.length() - 1.0).abs() < 1e-12 && (o.length() - 2.0).abs() < 1e-12);
    assert!(i.cross(o).length() < 1e-9 && i.dot(o) < 0.0, "opposite ways along one line: {i} {o}");
    // Handles on the point take smooth ones toward the neighbours.
    assert_eq!(aligned_handles(DVec3::ZERO, DVec3::ZERO, Some(before), at, Some(after)), smooth_handles(Some(before), at, Some(after)));
}

/// A beam 2 long along Z, 1 wide and 0.5 high: its two ends' corners, normals facing up.
fn beam() -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
    let positions = vec![[-0.5, 0.0, 1.0], [0.5, 0.5, 1.0], [-0.5, 0.0, -1.0], [0.5, 0.5, -1.0]];
    (positions, vec![[0.0, 1.0, 0.0]; 4])
}

#[test]
fn a_model_bent_along_a_curve_repeats_or_stretches_and_stays_under_its_vertex_limit() {
    let (positions, normals) = beam();
    let curve = line(DVec3::ZERO, DVec3::new(9.0, 0.0, 0.0));
    // 9 long, a 2 long model: 4.5 rounds to 5 copies, each stretched to 1.8.
    let repeated = bend(&curve, &positions, &normals, Fit::Repeat, [1.0, 1.0], 1000);
    assert_eq!((repeated.copies, repeated.wanted, repeated.positions.len()), (5, 5, 20));
    let xs: Vec<f32> = repeated.positions.iter().map(|p| p[0]).collect();
    assert!(xs.iter().all(|x| (-1e-4..=9.0001).contains(x)), "along the curve: {xs:?}");
    // The model's front (-Z) runs the way the curve does: its +Z end at the start of each copy.
    assert!(xs[0].abs() < 1e-4 && (xs[2] - 1.8).abs() < 1e-4 && (xs[4] - 1.8).abs() < 1e-4, "{xs:?}");
    // Its X goes to the curve's right (+Z running along +X), its Y up.
    assert!(repeated.positions[1][2] > 0.4 && repeated.positions[1][1] > 0.4, "{:?}", repeated.positions[1]);
    assert!(repeated.normals.iter().all(|n| (n[1] - 1.0).abs() < 1e-5), "up stays up on a level curve");

    let stretched = bend(&curve, &positions, &normals, Fit::Stretch, [2.0, 1.0], 1000);
    assert_eq!(stretched.copies, 1);
    assert!((stretched.positions[2][0] - 9.0).abs() < 1e-3 && (stretched.positions[1][2] - 1.0).abs() < 1e-5, "over all of it, twice as wide");

    // A limit of 10 vertices takes two whole copies of the 5 asked for.
    let capped = bend(&curve, &positions, &normals, Fit::Repeat, [1.0, 1.0], 10);
    assert_eq!((capped.copies, capped.wanted, capped.positions.len()), (2, 5, 8));
    // Nothing to lay on a curve of no length, or with no model.
    assert_eq!(bend(&Curve::new(vec![Point::new(DVec3::ONE)], false).unwrap(), &positions, &normals, Fit::Repeat, [1.0; 2], 1000).copies, 0);
    assert_eq!(bend(&curve, &[], &[], Fit::Repeat, [1.0; 2], 1000).copies, 0);
}

#[test]
fn a_bent_model_leans_with_the_curves_roll() {
    let (positions, normals) = beam();
    let along = DVec3::new(3.0, 0.0, 0.0);
    let rolled = |at: DVec3| Point { position: at, in_handle: -along, out_handle: along, roll: std::f64::consts::FRAC_PI_2 };
    let curve = Curve::new(vec![rolled(DVec3::ZERO), rolled(DVec3::new(9.0, 0.0, 0.0))], false).unwrap();
    let bent = bend(&curve, &positions, &normals, Fit::Stretch, [1.0, 1.0], 1000);
    // Rolled a quarter turn to the right, up is +Z and the right is -Y.
    assert!(bent.normals.iter().all(|n| (n[2] - 1.0).abs() < 1e-4), "{:?}", bent.normals);
    assert!(bent.positions[1][1] < -0.4 && bent.positions[1][2] > 0.4, "{:?}", bent.positions[1]);
}
