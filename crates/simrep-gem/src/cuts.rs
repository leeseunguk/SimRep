//! Agreement between a PA and its `.cuts.json` exact-surface sidecar.

use std::path::Path;

use serde::{Deserialize, Deserializer};
use simrep_core::Symmetry;
use simrep_io::PaFile;

use crate::{Error, Result};

/// The grid and electrode map of sidecar versions 1 to 3.
#[derive(Deserialize)]
struct Grid {
    dims: [usize; 3],
    spacing_mm: [f64; 3],
    symmetry: String,
    /// Version 1 omits mirrors; its readers take it as unmirrored.
    #[serde(default)]
    mirrors: [bool; 3],
    #[serde(default)]
    node_electrodes: Vec<Option<usize>>,
    node_electrode_runs: Option<Vec<(usize, usize, Option<usize>)>>,
}

/// Reject a `.cuts.json` sidecar written for another geometry than `pa`.
///
/// Compared are the grid, the electrode node mask and what the PA records of
/// the electrode numbering: PA0 representative nodes, one potential per PA0
/// electrode, and the numbers themselves in a `.pa#`. Electrodes without a PA0
/// index (not adjustable) are accepted, and so is a PA without any electrode
/// node, which has no mask to compare. A surface moved by less than a cell
/// that covers the same nodes gives an identical PA# and cannot be detected.
///
/// `sidecar` is the JSON document, e.g. `&mut serde_json::Deserializer` or
/// `&serde_json::Value`; the names appear in the error only, except that the
/// `.pa#` extension of `pa_name` marks potentials as electrode numbers.
pub fn check_cuts_sidecar<'de, D: Deserializer<'de>>(
    sidecar: D,
    sidecar_name: &str,
    pa: &PaFile,
    pa_name: &str,
) -> Result<()> {
    let grid = Grid::deserialize(sidecar).map_err(|e| Error(format!("{sidecar_name}: {e}")))?;
    let numbered = Path::new(pa_name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pa#"));
    match mismatch(&grid, pa, numbered) {
        None => Ok(()),
        Some(reason) => Err(Error(format!(
            "exact-surface sidecar {sidecar_name} does not match {pa_name}: {reason}. It probably \
             describes an earlier geometry; rerun refine-geometry to write both files together, or \
             fly with --no-cuts (Python: no_cuts=True) for staircase collisions"
        ))),
    }
}

fn mismatch(grid: &Grid, pa: &PaFile, numbered: bool) -> Option<String> {
    let a = &pa.array;
    let symmetry = if a.symmetry == Symmetry::Cylindrical {
        "cylindrical"
    } else {
        "planar"
    };
    let dims = [a.nx, a.ny, a.nz];
    let spacing = [a.dx_mm, a.dy_mm, a.dz_mm];
    let mirrors = [a.mirrors.x, a.mirrors.y, a.mirrors.z];
    if grid.dims != dims {
        return Some(format!(
            "the sidecar has {:?} grid points, the PA {dims:?}",
            grid.dims
        ));
    }
    if grid.spacing_mm != spacing {
        return Some(format!(
            "the sidecar has {:?} mm spacing, the PA {spacing:?}",
            grid.spacing_mm
        ));
    }
    if grid.symmetry != symmetry || grid.mirrors != mirrors {
        return Some(format!(
            "the sidecar is {} with mirrors {:?}, the PA {symmetry} with {mirrors:?}",
            grid.symmetry, grid.mirrors
        ));
    }
    let owners: Vec<Option<usize>> = match &grid.node_electrode_runs {
        Some(runs) => {
            let mut owners = Vec::with_capacity(a.electrodes.len());
            for &(start, end, number) in runs {
                if start != owners.len() || end < start || end > a.electrodes.len() {
                    return Some("its electrode runs do not cover the grid".into());
                }
                owners.resize(end, number);
            }
            owners
        }
        None => grid.node_electrodes.clone(),
    };
    if owners.len() != a.electrodes.len() {
        return Some("its electrode map does not cover the grid".into());
    }
    if !a.electrodes.contains(&true) {
        return None;
    }
    let different = owners
        .iter()
        .zip(&a.electrodes)
        .filter(|(owner, electrode)| owner.is_some() != **electrode)
        .count();
    if different > 0 {
        return Some(format!(
            "{different} of {} grid points are electrode in only one of them",
            owners.len()
        ));
    }
    let electrodes = || {
        owners
            .iter()
            .zip(&a.potentials)
            .filter_map(|(owner, &v)| owner.map(|n| (n, v)))
    };
    if let Some(pa0) = &pa.pa0 {
        for (number, &node) in pa0.electrode_indices.iter().enumerate().skip(1) {
            let owner = usize::try_from(node)
                .ok()
                .and_then(|i| owners.get(i).copied());
            if let Some(owner) = owner
                && owner != Some(number)
            {
                return Some(format!(
                    "electrode {number} of the PA is {} in the sidecar",
                    owner.map_or("vacuum".into(), |n| format!("electrode {n}"))
                ));
            }
        }
        let peak = electrodes().fold(0_f64, |m, (_, v)| m.max(v.abs()));
        let mut potentials = std::collections::BTreeMap::new();
        for (number, v) in electrodes() {
            if (v - *potentials.entry(number).or_insert(v)).abs() > 1e-6 * peak {
                return Some(format!(
                    "sidecar electrode {number} has more than one potential in the PA"
                ));
            }
        }
    } else if numbered && let Some((number, v)) = electrodes().find(|&(n, v)| n as f64 != v) {
        return Some(format!(
            "electrode {v} of the PA# is {number} in the sidecar"
        ));
    }
    None
}
