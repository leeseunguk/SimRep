//! Export dialog back end: electrode geometry, field grids, isopotential surfaces and SIMION PAs
//! of an open array, through `simrep-mesh` and `simrep-io` (trajectories: fly.rs).
//!
//! Coordinates follow the workbench: the array's placement (src/fly.rs `Placement`) is applied to
//! meshes in full and to grids as a translation (VTK image data cannot rotate). Every command
//! answers the files it wrote.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use simrep_core::{PotentialArray, Symmetry};
use simrep_io::{FastScalable, PaFile, write_pa};
use simrep_mesh::{
    Mesh, SurfaceOptions, Transform, electrode_surface_with_options, pa_isosurface, write_mesh,
    write_revolved_vts, write_vti,
};
use tauri::State;

use crate::fly::Placement;
use crate::overwrite;
use crate::pa::{PaError, Reason, file_name};
use crate::session::{AppState, Session};

fn fail(detail: impl Into<String>) -> PaError {
    PaError::new("export", detail)
}

/// An export error the UI states in its language (`reason.<code>`).
fn fail_with(reason: Reason) -> PaError {
    PaError::coded("export", reason)
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub struct Surface {
    angular_segments: usize,
    sweep_degrees: f64,
    extrusion_depth_mm: f64,
}

impl From<Surface> for SurfaceOptions {
    fn from(s: Surface) -> Self {
        Self {
            angular_segments: s.angular_segments,
            sweep_degrees: s.sweep_degrees,
            extrusion_depth_mm: s.extrusion_depth_mm,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum What {
    /// Electrode surfaces, one part per electrode (named by `names`: (electrode number, name)).
    #[serde(rename_all = "camelCase")]
    Geometry {
        surface: Surface,
        names: Vec<(usize, String)>,
    },
    /// Potential (+ field) grid: .vti (array chart) or .vts (cylindrical, revolved).
    #[serde(rename_all = "camelCase")]
    Grid {
        field: bool,
        angular_segments: usize,
        sweep_degrees: f64,
    },
    #[serde(rename_all = "camelCase")]
    Isosurface { potential: f64, surface: Surface },
    /// SIMION array: "pa" (field at the voltages), "paHash" (electrode numbers), "pa0" (fast-adjust set).
    #[serde(rename_all = "camelCase")]
    Pa { format: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    id: String,
    path: String,
    voltages: Vec<(usize, f64)>,
    placement: Option<Placement>,
    what: What,
    /// Existing files next to `path` the user agreed to replace (`path` itself: the save dialog asked).
    #[serde(default)]
    overwrite: Vec<String>,
}

/// Electrode number per point (fast-adjust .pa0, else the stored values: .pa# numbers / volts).
fn numbered(session: &Session) -> PotentialArray {
    let mut a = session.file.array.clone();
    if let Some(fast) = &session.fast {
        for (i, v) in a.potentials.iter_mut().enumerate() {
            *v = if a.electrodes[i] {
                fast.electrode_number(i).map_or(0.0, |n| n as f64)
            } else {
                0.0
            };
        }
    }
    a
}

/// Workbench transform of a placement, for meshes in PA mm.
fn transform(p: &Placement) -> Transform {
    let mut m = Transform::IDENTITY.0;
    for (row, m_row) in m.iter_mut().enumerate().take(3) {
        for (col, axis) in p.axes.iter().enumerate() {
            m_row[col] = axis[row] * p.scale;
        }
        m_row[3] = p.origin[row];
    }
    Transform(m)
}

fn place(mesh: &mut Mesh, placement: Option<&Placement>) -> Result<(), PaError> {
    if let Some(p) = placement.filter(|p| **p != Placement::IDENTITY) {
        for part in &mut mesh.parts {
            part.transform(transform(p))
                .map_err(|e| fail(e.to_string()))?;
        }
    }
    Ok(())
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    path.with_extension(format!("pa{suffix}"))
}

#[tauri::command]
pub async fn export_array(
    state: State<'_, AppState>,
    request: ExportRequest,
) -> Result<Vec<String>, PaError> {
    let session = state
        .get(&request.id)
        .ok_or_else(|| PaError::new("noSession", request.id.clone()))?;
    tauri::async_runtime::spawn_blocking(move || run(&session, request))
        .await
        .map_err(|e| PaError::new("unexpected", e.to_string()))?
}

fn run(session: &Session, r: ExportRequest) -> Result<Vec<String>, PaError> {
    let path = PathBuf::from(&r.path);
    let origin = r.placement.map_or([0.0; 3], |p| p.origin);
    let solved = || -> Result<_, PaError> {
        if session.is_pa_hash() {
            return Err(fail_with(Reason::new("unrefined")));
        }
        Ok(session.array(&r.voltages)?)
    };
    match r.what {
        What::Geometry { surface, names } => {
            let mut mesh =
                electrode_surface_with_options(&numbered(session), [0.0; 3], None, surface.into())
                    .map_err(|e| fail(e.to_string()))?;
            for part in &mut mesh.parts {
                if let Some((_, name)) = names
                    .iter()
                    .find(|(n, _)| part.name == format!("electrode-{n}"))
                {
                    part.name.clone_from(name);
                }
            }
            place(&mut mesh, r.placement.as_ref())?;
            write_mesh(&path, &mesh).map_err(|e| fail(e.to_string()))?;
        }
        What::Grid {
            field,
            angular_segments,
            sweep_degrees,
        } => {
            let array = solved()?;
            let vts = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("vts"));
            if vts {
                if array.symmetry != Symmetry::Cylindrical || array.nz != 1 {
                    return Err(fail_with(Reason::new("vtsNeedsCylindrical")));
                }
                write_revolved_vts(
                    &path,
                    &array,
                    origin,
                    field,
                    angular_segments,
                    sweep_degrees,
                )
                .map_err(|e| fail(e.to_string()))?;
            } else {
                write_vti(&path, &array, origin, field).map_err(|e| fail(e.to_string()))?;
            }
        }
        What::Isosurface { potential, surface } => {
            let array = solved()?;
            let mut mesh = pa_isosurface(&array, [0.0; 3], potential, surface.into())
                .map_err(|e| fail(e.to_string()))?;
            if mesh.parts.iter().all(|p| p.triangles.is_empty()) {
                return Err(fail_with(Reason::new("noIsosurface").with("v", potential)));
            }
            place(&mut mesh, r.placement.as_ref())?;
            write_mesh(&path, &mesh).map_err(|e| fail(e.to_string()))?;
        }
        What::Pa { format } => {
            return write_simion(session, &path, &format, &r.voltages, &r.overwrite);
        }
    }
    Ok(vec![file_name(&path)])
}

pub(crate) fn write_simion(
    session: &Session,
    path: &Path,
    format: &str,
    voltages: &[(usize, f64)],
    overwrite: &[String],
) -> Result<Vec<String>, PaError> {
    let io = |p: &Path, e: std::io::Error| fail(format!("{}: {e}", p.display()));
    match format {
        "pa" => {
            if session.is_pa_hash() {
                return Err(fail_with(Reason::new("unrefined")));
            }
            let mut file = session.file.clone();
            file.array = (*session.array(voltages)?).clone();
            file.pa0 = None;
            write_pa(path, &file).map_err(|e| io(path, e))?;
            Ok(vec![file_name(path)])
        }
        "paHash" => {
            let mut file = PaFile::new(numbered(session));
            file.array.refinable = true;
            file.ng = session.file.ng;
            write_pa(path, &file).map_err(|e| io(path, e))?;
            Ok(vec![file_name(path)])
        }
        "pa0" => {
            let fast = session
                .fast
                .as_ref()
                .ok_or_else(|| fail_with(Reason::new("noFastAdjustSet")))?;
            let mut base = session.file.clone();
            base.array = fast.superpose(&session.file.array, voltages)?;
            // A fast-scalable file also lists the voltages its field is at.
            if let Some(FastScalable::Voltages(values)) =
                base.pa0.as_mut().and_then(|p| p.scalable.as_mut())
            {
                for &(number, voltage) in voltages {
                    if let Some(v) = values.get_mut(number) {
                        *v = voltage;
                    }
                }
            }
            let bases: Vec<PathBuf> = fast
                .bases
                .iter()
                .map(|b| match b.number {
                    0 => sibling(path, "_"),
                    n => sibling(path, &n.to_string()),
                })
                .collect();
            let _claim = overwrite::claim(&bases, overwrite).map_err(fail_with)?;
            write_pa(path, &base).map_err(|e| io(path, e))?;
            let mut files = vec![file_name(path)];
            let mut basis = session.file.clone();
            basis.pa0 = None;
            basis.max_voltage = basis.max_voltage.max(100_000.0);
            for (b, out) in fast.bases.iter().zip(&bases) {
                basis.array.potentials.clone_from(&b.potentials);
                write_pa(out, &basis).map_err(|e| io(out, e))?;
                files.push(file_name(out));
            }
            Ok(files)
        }
        other => Err(fail(format!("unknown PA format {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::FastAdjust;
    use simrep_core::PotentialArray;
    use simrep_io::{Pa0Metadata, read_pa};

    fn two_electrodes() -> Session {
        let mut a = PotentialArray::new(5, 3, 1);
        for j in 0..3 {
            for i in [0, 4] {
                let k = a.index(i, j, 0).unwrap();
                a.electrodes[k] = true;
            }
        }
        // Electrode 1 at x = 0, electrode 2 at x = 4 (x = 0..4 linear between them).
        let solution = |n: usize| -> Vec<f64> {
            (0..15)
                .map(|k| (k % 5) as f64 / 4.0)
                .map(|t| 10_000.0 * if n == 1 { 1.0 - t } else { t })
                .collect()
        };
        let mut file = PaFile::new(a);
        file.max_voltage = 100_000.0;
        file.array.potentials = solution(1).iter().map(|v| v * 10.0 / 10_000.0).collect();
        let mut electrode_indices = vec![-1; 32];
        electrode_indices[1] = 0;
        electrode_indices[2] = 4;
        let mut values = vec![0.0; 32];
        values[1] = 10.0;
        file.pa0 = Some(Pa0Metadata {
            reference_voltage: 10_000.0,
            electrode_indices,
            scalable: Some(FastScalable::Voltages(values)),
        });
        let fast = FastAdjust::new(&file, vec![(1, solution(1)), (2, solution(2))]).unwrap();
        Session::new("lens.pa0".into(), file, Some(fast))
    }

    /// The save dialog asked about out.pa0 only: its bases out.pa1, out.pa2 need their own answer.
    #[test]
    fn a_pa0_export_replaces_no_basis_file_unasked() {
        let session = two_electrodes();
        let dir = std::env::temp_dir().join(format!("simrep-export-ask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("out.pa0");
        std::fs::write(&out, "old").unwrap();
        std::fs::write(dir.join("out.pa2"), "mine").unwrap();
        let refused = write_simion(&session, &out, "pa0", &[], &[]).err().unwrap();
        let json = serde_json::to_value(&refused).unwrap();
        assert_eq!(
            json["reason"]["params"]["names"],
            serde_json::json!(["out.pa2"])
        );
        assert_eq!(std::fs::read(&out).unwrap(), b"old");
        assert_eq!(std::fs::read(dir.join("out.pa2")).unwrap(), b"mine");
        assert!(!dir.join("out.pa1").exists());
        let files = write_simion(&session, &out, "pa0", &[], &["out.pa2".into()])
            .ok()
            .unwrap();
        assert_eq!(files, ["out.pa0", "out.pa1", "out.pa2"]);
        assert!(std::fs::read(dir.join("out.pa2")).unwrap().len() > 32);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A fast-scalable .pa0 names its electrodes' voltages in the trailer: the exported file must
    /// name the exported ones, or the next fast adjust starts from the wrong voltage.
    #[test]
    fn exported_fast_scalable_pa0_states_its_own_voltages() {
        let session = two_electrodes();
        let dir = std::env::temp_dir().join(format!("simrep-export-pa0-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("out.pa0");
        write_simion(&session, &out, "pa0", &[(1, 50.0), (2, 7.0)], &[])
            .ok()
            .unwrap();
        let back = read_pa(&out).unwrap();
        let fast = FastAdjust::load(&out, &back).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            serde_json::to_value(fast.status()).unwrap()["electrodes"],
            serde_json::json!([{"number": 1, "voltage": 50.0}, {"number": 2, "voltage": 7.0}])
        );
        let zero = fast.superpose(&back.array, &[(1, 0.0), (2, 0.0)]).unwrap();
        assert!(
            zero.potentials.iter().all(|v| v.abs() < 1e-9),
            "{:?}",
            zero.potentials
        );
    }
}
