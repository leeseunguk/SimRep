//! A converged report must bound the error independently of length unit and
//! voltage gauge, and must never describe a non-finite field.
use simrep_geom::{Electrode, SampledSdf, Sdf};
use simrep_solve::{
    adaptive::{AdaptiveGrid, Region},
    cutcell::CutCells,
    mg::{self, Geometry, Grid, Options},
};

/// Two parallel plates at x = 0 and the last x node; mirrors elsewhere.
fn plates(n: usize, h: f64) -> (Grid, Vec<bool>) {
    let grid = Grid {
        dims: [n, 9, 1],
        spacing: [h; 3],
        geometry: Geometry::Planar,
    };
    let fixed = (0..n * 9).map(|i| i % n == 0 || i % n == n - 1).collect();
    (grid, fixed)
}

fn plane(normal: f64, offset: f64, voltage: f64) -> Electrode {
    Electrode::new(
        voltage,
        Sdf::Plane {
            normal: [normal, 0.0, 0.0],
            offset,
        },
    )
}

fn equal_plate_error(h: f64) -> f64 {
    let (grid, fixed) = plates(129, h);
    let mut values: Vec<_> = fixed.iter().map(|&f| f64::from(f) * 100.0).collect();
    let options = Options {
        relative_tolerance: 1e-6,
        ..Default::default()
    };
    let report = mg::solve(&mut values, &fixed, grid, options).unwrap();
    assert!(report.converged);
    values
        .iter()
        .fold(0.0, |e, v| f64::max(e, (v - 100.0).abs()))
}

#[test]
fn equal_voltage_convergence_does_not_depend_on_the_length_unit() {
    // Maximum principle: |error| <= residual*L^2/8, with residual at most
    // tolerance*(2/h^2 + 2/h^2) * 1 V. The exact field is 100 V everywhere.
    let bound = 1e-6 * 4.0 * 128.0_f64.powi(2) / 8.0;
    let mut previous = None;
    for h in [0.125, 1.0, 16.0, 128.0] {
        let error = equal_plate_error(h);
        println!("equal plates h={h}: error={error:.6e} V, bound={bound:.6e} V");
        assert!(error <= bound, "h={h}: {error} V > {bound} V");
        // Powers of two scale every coefficient exactly.
        assert_eq!(*previous.get_or_insert(error), error);
    }
}

#[test]
fn nonfinite_fields_are_errors_not_convergence() {
    let (grid, fixed) = plates(9, 1.0);
    let mut values: Vec<_> = (0..81)
        .map(|i| match i % 9 {
            0 => -1e308,
            8 => 1e308,
            _ => 0.0,
        })
        .collect();
    assert!(mg::solve(&mut values, &fixed, grid, Options::default()).is_err());
    let mut values = vec![0.0; 81];
    let source = vec![1.7e308; 81];
    assert!(mg::solve_poisson(&mut values, &fixed, &source, grid, Options::default()).is_err());
}

fn adaptive_plates(low: f64, high: f64) -> AdaptiveGrid {
    // Neither surface lies on a node, so real cut distances are exercised.
    let electrodes = [plane(1.0, 0.5, low), plane(-1.0, -7.5, high)];
    let base = CutCells::new(
        Grid {
            dims: [9, 9, 1],
            spacing: [1.0; 3],
            geometry: Geometry::Planar,
        },
        [0.0; 3],
        &electrodes,
    )
    .unwrap();
    AdaptiveGrid::new(
        base,
        &[Region {
            bounds_mm: [[2.0, 2.0, 0.0], [5.0, 5.0, 0.0]],
            factor: 2,
        }],
        &electrodes,
    )
    .unwrap()
}

#[test]
fn adaptive_convergence_does_not_depend_on_the_voltage_gauge() {
    // One volt across the gap, floated. V(x) = gauge + (x - 0.5)/7 exactly.
    for gauge in [0.0, 1e4, 1e6] {
        let grid = adaptive_plates(gauge, gauge + 1.0);
        let options = Options {
            relative_tolerance: 1e-6,
            ..Default::default()
        };
        let solution = grid.solve(options).unwrap();
        assert!(solution.report.converged);
        let mut error = 0.0_f64;
        for (cuts, values) in std::iter::once((&grid.base, &solution.base))
            .chain(grid.patches.iter().map(|p| &p.cuts).zip(&solution.patches))
        {
            for (i, &value) in values.iter().enumerate() {
                if cuts.fixed[i] {
                    assert_eq!(value, cuts.values[i], "fixed voltage must be exact");
                    continue;
                }
                let x = cuts.origin[0] + (i % cuts.grid.dims[0]) as f64 * cuts.grid.spacing[0];
                error = error.max((value - gauge - (x - 0.5) / 7.0).abs());
            }
        }
        println!("adaptive gauge={gauge:e}: error={error:.6e} V");
        assert!(error < 1e-5, "gauge={gauge}: {error} V of a 1 V gap");
    }
}

#[test]
fn adaptive_nonfinite_load_is_an_error() {
    // The voltage is finite, but dividing by the cut distance overflows.
    assert!(
        adaptive_plates(0.0, 1.7e308)
            .solve(Options::default())
            .is_err()
    );
}

#[test]
fn reported_lipschitz_bound_prevents_a_lost_electrode() {
    // A 0.04-wide electrode at x=1.52 lies between the free nodes 1 and 2.
    // Its sampled field is three times the distance and reports that slope.
    let samples = (0..=400)
        .map(|i| 3.0 * ((f64::from(i) * 0.01 - 1.52).abs() - 0.02))
        .collect();
    let blade = SampledSdf::new([401, 1, 1], [0.0; 3], [0.01, 1.0, 1.0], samples).unwrap();
    let cuts = CutCells::new(
        Grid {
            dims: [5, 5, 1],
            spacing: [1.0; 3],
            geometry: Geometry::Planar,
        },
        [0.0; 3],
        &[
            plane(1.0, 0.0, 0.0),
            plane(-1.0, -4.0, 0.0),
            Electrode::new(1.0, blade),
        ],
    )
    .unwrap();
    let mut values = cuts.values.clone();
    let report = cuts.solve(&mut values, Options::default()).unwrap();
    assert!(report.converged);
    // Linear on both sides of the blade surfaces at 1.50 and 1.54.
    let exact = [0.0, 1.0 / 1.5, 2.0 / 2.46, 1.0 / 2.46, 0.0];
    println!("blade: {:?} vs {exact:?}", &values[..5]);
    for (i, value) in values.iter().enumerate() {
        assert!((value - exact[i % 5]).abs() < 1e-6, "x={}: {value}", i % 5);
    }
}

#[test]
fn patch_surfaces_do_not_depend_on_the_patch_size() {
    // Surfaces lie 0.1 h outside nodes 4 and 28, so the field is linear and
    // the cut stencil exact unless a node is snapped onto the metal.
    let electrodes = [plane(1.0, 3.9, 0.0), plane(-1.0, -28.1, 100.0)];
    let exact = |x: f64| 100.0 * (x - 3.9) / 24.2;
    for cells in [1, 2, 4, 8] {
        for factor in [2, 4] {
            let base = CutCells::new(
                Grid {
                    dims: [33, 33, 1],
                    spacing: [1.0; 3],
                    geometry: Geometry::Planar,
                },
                [0.0; 3],
                &electrodes,
            )
            .unwrap();
            let c = f64::from(cells);
            let grid = AdaptiveGrid::new(
                base,
                &[Region {
                    bounds_mm: [[4.0, 8.0, 0.0], [4.0 + c, 8.0 + c, 0.0]],
                    factor,
                }],
                &electrodes,
            )
            .unwrap();
            let patch = &grid.patches[0].cuts;
            // Same physical length in 2 h^2/L, hence second order in h.
            assert_eq!(
                patch.snap_distance * (factor * factor) as f64,
                grid.base.snap_distance
            );
            let solution = grid.solve(Options::default()).unwrap();
            assert!(solution.report.converged);
            let mut error = 0.0_f64;
            for (cuts, values) in [(&grid.base, &solution.base), (patch, &solution.patches[0])] {
                for (i, value) in values.iter().enumerate() {
                    let x = cuts.origin[0] + (i % cuts.grid.dims[0]) as f64 * cuts.grid.spacing[0];
                    if (4.0..=28.0).contains(&x) {
                        error = error.max((value - exact(x)).abs());
                    }
                }
            }
            println!("patch cells={cells} factor={factor}: error={error:.3e} V");
            assert!(error < 1e-5, "{cells} cells, factor {factor}: {error} V");
        }
    }
}

#[test]
fn a_patch_never_snaps_a_node_that_is_free_in_the_base() {
    // The base snaps farther than the patch. The reverse would put a
    // conductor voltage inside the coarse field at the shared boundary.
    for offset in [0.02, 0.05, 0.07, 0.1, 0.2, 0.4] {
        let electrodes = [plane(1.0, 4.0 - offset, 0.0), plane(-1.0, -28.0, 100.0)];
        let base = CutCells::new(
            Grid {
                dims: [33, 33, 1],
                spacing: [1.0; 3],
                geometry: Geometry::Planar,
            },
            [0.0; 3],
            &electrodes,
        )
        .unwrap();
        let grid = AdaptiveGrid::new(
            base,
            &[Region {
                bounds_mm: [[2.0, 8.0, 0.0], [6.0, 12.0, 0.0]],
                factor: 2,
            }],
            &electrodes,
        )
        .unwrap();
        let patch = &grid.patches[0];
        for y in patch.lo[1]..=patch.hi[1] {
            for x in patch.lo[0]..=patch.hi[0] {
                let fine = 2 * (x - patch.lo[0]) + patch.cuts.grid.dims[0] * 2 * (y - patch.lo[1]);
                assert!(!patch.cuts.fixed[fine] || grid.base.fixed[x + 33 * y]);
            }
        }
    }
}

/// Grids where one direction is far more strongly coupled than another, with
/// plates across the weak axis. The discrete solution is exactly linear.
const STIFF_GRIDS: [([usize; 3], [f64; 3], usize); 8] = [
    ([200, 2, 1], [1.0; 3], 0),
    ([3, 300, 1], [1.0; 3], 1),
    ([2, 2, 300], [1.0; 3], 2),
    ([201, 201, 2], [1.0; 3], 0),
    ([100, 100, 1], [1.0, 0.01, 1.0], 0),
    ([4, 4, 1], [1.0, 0.01, 1.0], 0),
    ([40, 40, 40], [1.0, 1.0, 0.1], 0),
    ([33, 33, 33], [0.01, 0.1, 1.0], 2),
];

#[test]
fn stiff_grids_converge_within_the_default_cycle_budget() {
    for cylindrical in [false, true] {
        for (dims, spacing, axis) in STIFF_GRIDS {
            // Along r the plates would give a logarithm, not a linear field.
            if cylindrical && (dims[2] > 1 || axis == 0) {
                continue;
            }
            let geometry = if cylindrical {
                Geometry::Cylindrical { radial_origin: 0.0 }
            } else {
                Geometry::Planar
            };
            let grid = Grid {
                dims,
                spacing,
                geometry,
            };
            let count = dims.iter().product();
            let along =
                |i: usize| [i % dims[0], i / dims[0] % dims[1], i / dims[0] / dims[1]][axis];
            let last = dims[axis] - 1;
            let fixed: Vec<_> = (0..count)
                .map(|i| along(i) == 0 || along(i) == last)
                .collect();
            let mut values: Vec<_> = (0..count)
                .map(|i| f64::from(along(i) == last) * 100.0)
                .collect();
            let report = mg::solve(&mut values, &fixed, grid, Options::default()).unwrap();
            let error = (0..count)
                .map(|i| (values[i] - 100.0 * along(i) as f64 / last as f64).abs())
                .fold(0.0, f64::max);
            println!(
                "{dims:?} {spacing:?} {geometry:?}: cycles={} error={error:.3e} V",
                report.iterations
            );
            assert!(report.converged, "{dims:?} {spacing:?}");
            assert!(error < 1e-3, "{dims:?} {spacing:?}: {error} V");
        }
    }
}
