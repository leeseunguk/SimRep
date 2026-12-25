//! Outputs never destroy the inputs or results they were computed from.
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const LENS: &str = "pa_define(21,21,1,planar,none)\n\
    e(1){fill{within{box(0,0,0,20)}}}\ne(2){fill{within{box(20,0,20,20)}}}\n";

fn invoke(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_simrep"))
        .args(args)
        .env("RAYON_NUM_THREADS", "2")
        .current_dir(dir)
        .output()
        .unwrap()
}

fn run(dir: &Path, args: &[&str]) {
    let output = invoke(dir, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn rejected(dir: &Path, args: &[&str], preserved: &[&str]) {
    let before: Vec<_> = preserved
        .iter()
        .map(|name| fs::read(dir.join(name)).unwrap())
        .collect();
    let output = invoke(dir, args);
    for (name, bytes) in preserved.iter().zip(before) {
        assert!(
            fs::read(dir.join(name)).unwrap() == bytes,
            "{args:?} changed {name}"
        );
    }
    assert_eq!(output.status.code(), Some(1), "{args:?}");
}

fn fixture(dir: &Path) {
    fs::write(dir.join("lens.gem"), LENS).unwrap();
    run(dir, &["gem2pa", "lens.gem", "lens.pa#"]);
    run(dir, &["refine", "lens.pa#", "--device", "cpu"]);
    let ions: String = (0..4)
        .map(|k| format!("0,100,1,5,{},0,0,0,100\n", 5 + k))
        .collect();
    fs::write(dir.join("ions.ion"), ions).unwrap();
}

const FLY: &[&str] = &[
    "fly",
    "--pa",
    "lens.pa0",
    "--particles",
    "ions.ion",
    "--device=cpu",
    "--no-cuts",
];

#[test]
fn merge_refuses_aliased_shard_paths_and_shard_trajectories() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fixture(dir);
    for (shard, csv, trajectories) in [
        ("1/2", "a.csv", "merged.trajectories.csv"),
        ("2/2", "b.csv", "b.trajectories.csv"),
    ] {
        let mut args = FLY.to_vec();
        args.extend([
            "--shard",
            shard,
            "--output",
            csv,
            "--trajectories",
            trajectories,
        ]);
        run(dir, &args);
    }
    let shards = [
        "a.csv",
        "a.csv.json",
        "b.csv",
        "b.csv.json",
        "merged.trajectories.csv",
    ];
    rejected(
        dir,
        &["merge-flights", "./a.csv", "a.csv", "b.csv"],
        &shards,
    );
    rejected(
        dir,
        &["merge-flights", "merged.csv", "a.csv", "b.csv"],
        &shards,
    );
    run(dir, &["merge-flights", "all.csv", "a.csv", "b.csv"]);
}

#[test]
fn flight_and_conversion_outputs_do_not_replace_their_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fixture(dir);
    for output in ["lens.pa0", "./lens.pa0", "./ions.ion"] {
        let mut args = FLY.to_vec();
        args.extend(["--output", output]);
        rejected(dir, &args, &["lens.pa0", "ions.ion"]);
        let mut args = FLY.to_vec();
        args.extend(["--output", "out.csv", "--trajectories", output]);
        rejected(dir, &args, &["lens.pa0", "ions.ion"]);
    }
    let mut args = FLY.to_vec();
    args.extend(["--output", "out.csv", "--trajectories", "./out.csv"]);
    rejected(dir, &args, &[]);
    rejected(dir, &["gem2pa", "lens.gem", "./lens.gem"], &["lens.gem"]);
}

#[test]
fn failed_flight_leaves_no_sidecar_from_an_earlier_run() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fixture(dir);
    let mut args = FLY.to_vec();
    args.extend(["--output", "out.csv"]);
    run(dir, &args);
    assert!(dir.join("out.csv.json").is_file());
    args.extend(["--duration-us", "0.01"]);
    rejected(dir, &args, &[]);
    assert!(
        fs::read_to_string(dir.join("out.csv"))
            .unwrap()
            .contains("time_limit")
    );
    assert!(!dir.join("out.csv.json").exists());
}

/// A full disk or quota during `refine FILE.pa` must keep the original PA.
#[cfg(unix)]
#[test]
fn interrupted_refine_write_keeps_the_input_array() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fixture(dir);
    fs::copy(dir.join("lens.pa#"), dir.join("plain.pa")).unwrap();
    let original = fs::read(dir.join("plain.pa")).unwrap();
    let output = Command::new("sh")
        .args([
            "-c",
            "trap '' XFSZ; ulimit -f 1; exec \"$0\" refine plain.pa --device cpu",
            env!("CARGO_BIN_EXE_simrep"),
        ])
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(fs::read(dir.join("plain.pa")).unwrap() == original);
    assert!(
        fs::read_dir(dir).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains(".tmp"))
    );
    // Replacement follows links and keeps the destination's permissions.
    use std::os::unix::fs::PermissionsExt;
    std::os::unix::fs::symlink("plain.pa", dir.join("link.pa")).unwrap();
    fs::set_permissions(dir.join("plain.pa"), fs::Permissions::from_mode(0o600)).unwrap();
    run(dir, &["refine", "link.pa", "--device", "cpu"]);
    assert!(
        fs::symlink_metadata(dir.join("link.pa"))
            .unwrap()
            .is_symlink()
    );
    assert!(fs::read(dir.join("plain.pa")).unwrap() != original);
    let mode = fs::metadata(dir.join("plain.pa")).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
}

/// An interrupted sidecar write must not leave half of a new sidecar.
#[cfg(unix)]
#[test]
fn interrupted_refine_geometry_keeps_the_previous_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let vertices: String = (0..600)
        .map(|k| {
            let (y, x) = (f64::from(k) * std::f64::consts::TAU / 600.0).sin_cos();
            format!("{},{},", 5.0 + 3.0 * x, 5.0 + 3.0 * y)
        })
        .collect();
    fs::write(
        dir.join("lens.gem"),
        format!(
            "pa_define(11,11,1,planar,none)\ne(1){{fill{{within{{polyline({})}}}}}}\n",
            vertices.trim_end_matches(',')
        ),
    )
    .unwrap();
    let args = "refine-geometry lens.gem --electrode=1=1:1 --out=lens --gap-check=off";
    run(dir, &args.split(' ').collect::<Vec<_>>());
    let original = fs::read(dir.join("lens.cuts.json")).unwrap();
    assert!(original.len() > 8192 && fs::metadata(dir.join("lens.pa#")).unwrap().len() < 2048);
    let output = Command::new("sh")
        .args([
            "-c",
            &format!("trap '' XFSZ; ulimit -f 8; exec \"$0\" {args}"),
            env!("CARGO_BIN_EXE_simrep"),
        ])
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(fs::read(dir.join("lens.cuts.json")).unwrap() == original);
}

#[test]
fn refine_geometry_writes_electrodes_above_100_kilovolts() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    fs::write(dir.join("lens.gem"), LENS).unwrap();
    for extra in [&[][..], &["--refine-region=4,4,0,12,12,0:2"][..]] {
        let mut args = vec![
            "refine-geometry",
            "lens.gem",
            "--electrode=1=1:-200000",
            "--electrode=2=2:200000",
            "--out=hv",
        ];
        args.extend(extra);
        run(dir, &args);
        let pa = simrep_io::read_pa(dir.join("hv.pa0")).unwrap();
        assert_eq!(pa.max_voltage, 210_000.0);
        assert_eq!(pa.array.potentials[0], -200_000.0);
        assert_eq!(pa.array.potentials[20], 200_000.0);
        assert!(pa.array.potentials[10].abs() < 1e-3);
    }
}

#[test]
fn sidecars_of_another_geometry_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let gem = |first: u8, second: u8, x: f64, points: usize| {
        format!(
            "pa_define({points},21,1,planar,none)\ne({first}){{fill{{within{{box(0,0,2,20)}}}}}}\n\
             e({second}){{fill{{within{{box({x},0,20,20)}}}}}}\n"
        )
    };
    fs::write(dir.join("ions.ion"), "0,100,1,5,10,0,0,0,100\n").unwrap();
    let fly = |extra: &[&str]| {
        let mut args = vec![
            "fly",
            "--pa",
            "lens.pa0",
            "--particles=ions.ion",
            "--device=cpu",
            "--output=out.csv",
        ];
        args.extend(extra);
        invoke(dir, &args)
    };
    let staircase = |text: String| {
        fs::write(dir.join("lens.gem"), text).unwrap();
        run(dir, &["gem2pa", "lens.gem", "lens.pa#"]);
        run(dir, &["refine", "lens.pa#", "--device", "cpu"]);
    };
    fs::write(dir.join("lens.gem"), gem(1, 2, 12.0, 21)).unwrap();
    run(
        dir,
        &[
            "refine-geometry",
            "lens.gem",
            "--electrode=1=1:0",
            "--electrode=2=2:0",
            "--out=lens",
        ],
    );
    let aperture = ["aperture-check", "--pa=lens.pa0", "--line=1,10,0,13,10,0"];
    assert!(fly(&[]).status.success());
    run(dir, &aperture);
    // The documented staircase comparison keeps the sidecar's own node mask.
    run(dir, &["refine", "lens.pa#", "--device", "cpu"]);
    assert!(fly(&[]).status.success());
    run(dir, &aperture);

    // Moved electrode, swapped numbers, one renumbered electrode, other grid.
    for text in [
        gem(1, 2, 17.0, 21),
        gem(2, 1, 12.0, 21),
        gem(1, 3, 12.0, 21),
        gem(1, 2, 12.0, 23),
    ] {
        staircase(text.clone());
        fs::copy(dir.join("lens.cuts.json"), dir.join("other.json")).unwrap();
        for (extra, sidecar) in [
            (&[][..], "lens.cuts.json"),
            (&["--cuts=other.json"][..], "other.json"),
            (
                &["--no-cuts", "--surface-collisions=all"][..],
                "lens.cuts.json",
            ),
        ] {
            let output = fly(extra);
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            assert_eq!(output.status.code(), Some(1), "{text}{extra:?}: {stderr}");
            for part in [sidecar, "lens.pa0", "refine-geometry", "--no-cuts"] {
                assert!(stderr.contains(part), "{part}: {stderr}");
            }
        }
        assert_eq!(invoke(dir, &aperture).status.code(), Some(1), "{text}");
        assert!(fly(&["--no-cuts"]).status.success());
    }
}

/// Differences between a PA and its own sidecar that do not mean "stale".
#[test]
fn sidecars_of_the_same_geometry_are_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    // Electrode 1 also has a foil between grid nodes; electrode 2 ends just
    // before a node, which the solver snaps but no PA marks as electrode.
    fs::write(
        dir.join("lens.gem"),
        "pa_define(21,21,1,planar,y)\n\
         e(1){fill{within{box(0,0,2,20)}} fill{within{box(8.3,6,8.6,20)}}}\n\
         e(2){fill{within{box(14.00001,3,20,20)}}}\n",
    )
    .unwrap();
    fs::write(dir.join("ions.ion"), "0,100,1,5,1,0,0,0,100\n").unwrap();
    run(
        dir,
        &[
            "refine-geometry",
            "lens.gem",
            "--electrode=1=1:0",
            "--electrode=2=2:50",
            "--sidecar-dense-sdf",
            "--out=lens",
        ],
    );
    let dense: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("lens.cuts.json")).unwrap()).unwrap();
    assert!(dense["solver_fixed"][14 + 21 * 10].as_bool().unwrap());
    let mut v2 = dense.clone();
    v2["version"] = 2.into();
    let mut v1 = dense.clone();
    v1["version"] = 1.into();
    for key in ["sampled_sdfs", "source_geometry", "electrode_numbers"] {
        v1.as_object_mut().unwrap().remove(key);
    }
    fs::write(dir.join("v2.json"), v2.to_string()).unwrap();
    fs::write(dir.join("v1.json"), v1.to_string()).unwrap();
    // An electrode that is not adjustable has no representative node.
    let mut fixed = simrep_io::read_pa(dir.join("lens.pa0")).unwrap();
    fixed.pa0.as_mut().unwrap().electrode_indices[2] = -1;
    simrep_io::write_pa(dir.join("fixed.pa0"), &fixed).unwrap();
    for pa in ["lens.pa0", "lens.pa#", "lens.pa1", "fixed.pa0"] {
        for cuts in ["lens.cuts.json", "v2.json", "v1.json"] {
            run(
                dir,
                &[
                    "fly",
                    "--pa",
                    pa,
                    "--cuts",
                    cuts,
                    "--particles=ions.ion",
                    "--device=cpu",
                ],
            );
        }
    }
}
