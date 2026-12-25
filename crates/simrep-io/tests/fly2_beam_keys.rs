//! Key precedence in `standard_beam`, for the Lua and the literal reader.
//! Expected values are SIMION 2024 `create_ionfile` exports.
use simrep_io::parse_fly2;

fn beam(keys: &str) -> std::io::Result<([f64; 3], f64)> {
    let source = format!("particles {{ standard_beam {{ mass=100, charge=1, {keys} }} }}");
    parse_fly2(&source).map(|p| (p[0].direction, p[0].energy_ev))
}

#[test]
fn velocity_and_speed_override_other_directions_and_energy() {
    let speed_3 = 4.6639211356209;
    for (keys, direction, energy) in [
        (
            "velocity=vector(0,-3,0), pupil=vector(0,0,5)",
            [0., -1., 0.],
            speed_3,
        ),
        (
            "velocity=vector(0,-3,0), window=vector(0,0,5)",
            [0., -1., 0.],
            speed_3,
        ),
        (
            "velocity=vector(0,-3,0), direction=vector(-1,0,0)",
            [0., -1., 0.],
            speed_3,
        ),
        ("velocity=vector(0,-3,0), az=90", [0., -1., 0.], speed_3),
        ("velocity=vector(0,-3,0), speed=7", [0., -1., 0.], speed_3),
        ("velocity=vector(0,-3,0), ke=7", [0., -1., 0.], speed_3),
        ("velocity=vector(0,0,0), ke=5", [1., 0., 0.], 0.),
        ("speed=2, ke=5", [1., 0., 0.], 2.0728538380537),
        (
            "speed=2, direction=vector(0,3,0)",
            [0., 1., 0.],
            2.0728538380537,
        ),
        ("pupil=vector(0,5,0)", [0., 1., 0.], 0.1),
        ("pupil_position=vector(0,5,0)", [0., 1., 0.], 0.1),
        ("window=vector(0,5,0)", [0., -1., 0.], 0.1),
    ] {
        let (d, ke) = beam(keys).unwrap();
        assert!(
            (0..3).all(|a| (d[a] - direction[a]).abs() < 1e-12) && (ke - energy).abs() < 1e-11,
            "{keys}: {d:?} {ke}"
        );
    }
}

/// SIMION: "... cannot both be defined". `pupil_position` is a SimRep alias.
#[test]
fn contradictory_beam_keys_are_errors() {
    for keys in [
        "direction=vector(-1,0,0), pupil=vector(0,0,5)",
        "direction=vector(-1,0,0), window=vector(0,0,5)",
        "direction=vector(-1,0,0), az=90",
        "direction=vector(-1,0,0), el=90",
        "az=90, pupil=vector(0,0,5)",
        "el=90, window=vector(0,0,5)",
        "window=vector(0,5,0), pupil=vector(0,0,5)",
        "position=vector(1,2,3), x=9",
        "pupil=vector(0,5,0), pupil_position=vector(0,0,5)",
        "az=90, pupil_position=vector(0,0,5)",
    ] {
        let error = beam(keys).expect_err(keys).to_string();
        assert!(error.contains("cannot both be defined"), "{keys}: {error}");
    }
}
