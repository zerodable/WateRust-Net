use std::time::Instant;

use crate::model::network::{QualityType, SimulationError, SimulationResults};

#[cfg(not(epanet_stub))]
use std::collections::HashMap;
#[cfg(not(epanet_stub))]
use std::ffi::{CStr, CString};
#[cfg(not(epanet_stub))]
use std::os::raw::{c_char, c_long};
#[cfg(not(epanet_stub))]
use std::ptr;
#[cfg(not(epanet_stub))]
use std::sync::Arc;

#[cfg(not(epanet_stub))]
use crate::engine::ffi;
#[cfg(not(epanet_stub))]
use crate::model::network::{FlowUnits, LinkStepResult, NodeStepResult, SimulationCompletion, SimulationStep, StepMap};

#[cfg(not(epanet_stub))]
struct HydGuard(ffi::EN_Project);

#[cfg(not(epanet_stub))]
impl Drop for HydGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ffi::EN_closeH(self.0);
            }
        }
    }
}

#[cfg(not(epanet_stub))]
struct QualGuard(ffi::EN_Project);

#[cfg(not(epanet_stub))]
impl Drop for QualGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ffi::EN_closeQ(self.0);
            }
        }
    }
}

pub fn is_stub_engine() -> bool {
    cfg!(epanet_stub)
}

pub fn run_inp_simulation(
    inp_path: &str,
    quality_type: QualityType,
) -> Result<SimulationResults, SimulationError> {
    let start = Instant::now();
    let temp_dir = tempfile::Builder::new()
        .prefix("waterust_sim_")
        .tempdir_in(crate::platform::app_temp_dir())
        .map_err(|e| SimulationError {
            summary: format!("Gagal membuat direktori sementara simulasi: {e}"),
            details: Vec::new(),
            raw_report: String::new(),
        })?;
    let rpt_path = temp_dir.path().join("run.rpt");
    let out_path = temp_dir.path().join("run.out");
    let rpt_str = rpt_path.to_string_lossy().to_string();
    let out_str = out_path.to_string_lossy().to_string();

    let run_outcome = {
        let mut project = EpanetProject::new().map_err(|msg| SimulationError {
            summary: msg,
            details: Vec::new(),
            raw_report: String::new(),
        })?;
        project.open_inp(inp_path, &rpt_str, &out_str).and_then(|_| {
            let mut res = project.solve_full(quality_type)?;
            if let Err(rep_err) = project.write_report() {
                if res.warnings.len() < 48 {
                    res.warnings.push(format!("EN_report warning: {rep_err}"));
                }
            }
            Ok(res)
        })
    };

    let raw_report = std::fs::read_to_string(&rpt_path).unwrap_or_default();
    drop(temp_dir);

    match run_outcome {
        Ok(mut results) => {
            for line in extract_report_diagnostics(&raw_report) {
                if !results.warnings.iter().any(|w| w == &line) && results.warnings.len() < 48 {
                    results.warnings.push(line);
                }
            }
            results.report_text = if raw_report.is_empty() {
                "Laporan EPANET (.rpt) tidak tersedia.".into()
            } else {
                raw_report
            };
            results.elapsed_ms = start.elapsed().as_millis();
            Ok(results)
        }
        Err(summary) => {
            let mut details = extract_report_diagnostics(&raw_report);
            if details.is_empty() {
                details.push(summary.clone());
            }
            Err(SimulationError {
                summary,
                details,
                raw_report,
            })
        }
    }
}

pub fn extract_report_diagnostics(report: &str) -> Vec<String> {
    let lines: Vec<&str> = report.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        let upper = trimmed.to_uppercase();
        let is_diag = upper.contains("INPUT ERROR")
            || upper.starts_with("ERROR ")
            || upper.contains("WARNING:")
            || upper.contains("SYSTEM UNBALANCED")
            || upper.contains("NEGATIVE PRESSURES")
            || upper.contains("CANNOT DELIVER")
            || upper.contains("DISCONNECTED");
        if is_diag && !trimmed.is_empty() {
            let mut entry = trimmed.to_string();
            if upper.contains("FOLLOWING LINE") || upper.contains("INPUT ERROR") {
                if let Some(next_line) = lines.get(i + 1) {
                    let nt = next_line.trim();
                    if !nt.is_empty() && !nt.to_uppercase().starts_with("INPUT ERROR") {
                        entry.push_str(&format!("  ->  {nt}"));
                        i += 1;
                    }
                }
            }
            if !out.contains(&entry) {
                out.push(entry);
            }
        }
        i += 1;
    }
    out
}

pub struct EpanetProject {
    #[cfg(not(epanet_stub))]
    handle: ffi::EN_Project,
    #[cfg(epanet_stub)]
    _stub: (),
}

impl EpanetProject {
    pub fn new() -> Result<Self, String> {
        #[cfg(epanet_stub)]
        {
            Ok(Self { _stub: () })
        }
        #[cfg(not(epanet_stub))]
        {
            let mut handle: ffi::EN_Project = ptr::null_mut();
            let code = unsafe { ffi::EN_createproject(&mut handle) };
            if code != 0 {
                return Err(format!("EN_createproject gagal (kode {code})"));
            }
            Ok(Self { handle })
        }
    }

    pub fn open_inp(&mut self, inp_path: &str, rpt_path: &str, out_path: &str) -> Result<(), String> {
        #[cfg(epanet_stub)]
        {
            let _ = (inp_path, rpt_path, out_path);
            Err("Mode stub aktif: salin folder native/epanet/ dari build sebelumnya lalu cargo build --release.".into())
        }
        #[cfg(not(epanet_stub))]
        {
            let c_inp = CString::new(inp_path).map_err(|e| e.to_string())?;
            let c_rpt = CString::new(rpt_path).map_err(|e| e.to_string())?;
            let c_out = CString::new(out_path).map_err(|e| e.to_string())?;

            let code = unsafe {
                ffi::EN_open(
                    self.handle,
                    c_inp.as_ptr(),
                    c_rpt.as_ptr(),
                    c_out.as_ptr(),
                )
            };
            if code > 100 {
                return Err(self.last_error(code));
            }
            Ok(())
        }
    }

    pub fn write_report(&mut self) -> Result<(), String> {
        #[cfg(not(epanet_stub))]
        {
            let code = unsafe { ffi::EN_report(self.handle) };
            if code != 0 {
                return Err(self.last_error(code));
            }
        }
        Ok(())
    }

    pub fn solve_full(&mut self, quality_type: QualityType) -> Result<SimulationResults, String> {
        #[cfg(epanet_stub)]
        {
            let _ = quality_type;
            Err("Mode stub aktif: belum ada engine C OWA-EPANET terkompilasi.".into())
        }
        #[cfg(not(epanet_stub))]
        {
            #[allow(clippy::unnecessary_cast)]
            const EN_NODECOUNT: i32 = ffi::EN_CountType_EN_NODECOUNT as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_LINKCOUNT: i32 = ffi::EN_CountType_EN_LINKCOUNT as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_SAVE: i32 = ffi::EN_InitHydOption_EN_SAVE as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_DEMAND: i32 = ffi::EN_NodeProperty_EN_DEMAND as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_HEAD: i32 = ffi::EN_NodeProperty_EN_HEAD as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_PRESSURE: i32 = ffi::EN_NodeProperty_EN_PRESSURE as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_QUALITY: i32 = ffi::EN_NodeProperty_EN_QUALITY as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_DEMANDDEFICIT: i32 = ffi::EN_NodeProperty_EN_DEMANDDEFICIT as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_LEAKAGEFLOW: i32 = ffi::EN_NodeProperty_EN_LEAKAGEFLOW as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_LENGTH: i32 = ffi::EN_LinkProperty_EN_LENGTH as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_FLOW: i32 = ffi::EN_LinkProperty_EN_FLOW as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_VELOCITY: i32 = ffi::EN_LinkProperty_EN_VELOCITY as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_HEADLOSS: i32 = ffi::EN_LinkProperty_EN_HEADLOSS as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_STATUS: i32 = ffi::EN_LinkProperty_EN_STATUS as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_ENERGY: i32 = ffi::EN_LinkProperty_EN_ENERGY as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_PUMP_STATE: i32 = ffi::EN_LinkProperty_EN_PUMP_STATE as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_LINK_LEAKAGE: i32 = ffi::EN_LinkProperty_EN_LINK_LEAKAGE as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_PIPE: i32 = ffi::EN_LinkType_EN_PIPE as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_PUMP: i32 = ffi::EN_LinkType_EN_PUMP as i32;

            let mut node_count = 0i32;
            let mut link_count = 0i32;
            let mut unit_code = 5i32;

            // SAFETY: `self.handle` is a live, opened OWA-EPANET 2.3 project handle owned exclusively by `&mut self`;
            // all output pointers reference valid stack-allocated locals for the duration of each FFI call.
            let c1 = unsafe { ffi::EN_getcount(self.handle, EN_NODECOUNT, &mut node_count) };
            if c1 != 0 {
                return Err(self.last_error(c1));
            }
            let c2 = unsafe { ffi::EN_getcount(self.handle, EN_LINKCOUNT, &mut link_count) };
            if c2 != 0 {
                return Err(self.last_error(c2));
            }
            let c_fu = unsafe { ffi::EN_getflowunits(self.handle, &mut unit_code) };
            if c_fu != 0 {
                return Err(format!("Gagal membaca satuan aliran (EN_getflowunits): {}", self.last_error(c_fu)));
            }
            let units = FlowUnits::from_epanet_code(unit_code);

            #[allow(clippy::unnecessary_cast)]
            const EN_JUNCTION: i32 = ffi::EN_NodeType_EN_JUNCTION as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_DURATION: i32 = ffi::EN_TimeParameter_EN_DURATION as i32;
            #[allow(clippy::unnecessary_cast)]
            const EN_HYDSTEP: i32 = ffi::EN_TimeParameter_EN_HYDSTEP as i32;

            const MIN_STEP_CAP: usize = 20_000;
            const MAX_STEP_CAP: usize = 50_000;

            let mut duration_sec: c_long = 0;
            let mut hydstep_sec: c_long = 3600;
            let c_dur = unsafe { ffi::EN_gettimeparam(self.handle, EN_DURATION, &mut duration_sec) };
            if c_dur != 0 {
                return Err(format!("Gagal membaca durasi simulasi (EN_gettimeparam DURATION): {}", self.last_error(c_dur)));
            }
            let c_hs = unsafe { ffi::EN_gettimeparam(self.handle, EN_HYDSTEP, &mut hydstep_sec) };
            if c_hs != 0 {
                return Err(format!("Gagal membaca hydraulic timestep (EN_gettimeparam HYDSTEP): {}", self.last_error(c_hs)));
            }
            let est_steps = if hydstep_sec > 0 && duration_sec > 0 {
                ((duration_sec as usize) / (hydstep_sec as usize)).saturating_add(1024)
            } else {
                MIN_STEP_CAP
            };
            // Hard memory-safety cap: up to MAX_STEP_CAP (50,000 steps; e.g. 7-day 1-min EPS = 10,080 steps).
            // Any run hitting this cap is explicitly marked `SimulationCompletion::Truncated`.
            let max_steps = est_steps.clamp(MIN_STEP_CAP, MAX_STEP_CAP);

            let mut node_ids = Vec::with_capacity(node_count.max(0) as usize);
            let mut node_is_junction = Vec::with_capacity(node_count.max(0) as usize);
            let mut has_any_junction = false;
            for i in 1..=node_count {
                let mut buf: [c_char; 64] = [0; 64];
                let code = unsafe { ffi::EN_getnodeid(self.handle, i, buf.as_mut_ptr()) };
                if code != 0 {
                    return Err(self.last_error(code));
                }
                let mut ntype = EN_JUNCTION;
                let c_nt = unsafe { ffi::EN_getnodetype(self.handle, i, &mut ntype) };
                if c_nt != 0 {
                    return Err(format!("Gagal membaca tipe node index {i} (EN_getnodetype): {}", self.last_error(c_nt)));
                }
                let is_j = ntype == EN_JUNCTION;
                if is_j {
                    has_any_junction = true;
                }
                buf[buf.len() - 1] = 0;
                let id = unsafe { CStr::from_ptr(buf.as_ptr()) }
                    .to_string_lossy()
                    .into_owned();
                node_ids.push(id);
                node_is_junction.push(is_j);
            }

            let mut link_ids = Vec::with_capacity(link_count.max(0) as usize);
            // Positive pipe length (in active length units) for pipes (EN_CVPIPE=0, EN_PIPE=1);
            // 0.0 for pumps and valves (which report total headloss / head gain, not unit headloss).
            let mut link_pipe_len = Vec::with_capacity(link_count.max(0) as usize);
            let mut link_is_pump = Vec::with_capacity(link_count.max(0) as usize);
            let mut has_any_pipe = false;
            for i in 1..=link_count {
                let mut buf: [c_char; 64] = [0; 64];
                let code = unsafe { ffi::EN_getlinkid(self.handle, i, buf.as_mut_ptr()) };
                if code != 0 {
                    return Err(self.last_error(code));
                }
                let mut ltype = EN_PIPE;
                let c_lt = unsafe { ffi::EN_getlinktype(self.handle, i, &mut ltype) };
                if c_lt != 0 {
                    return Err(format!(
                        "Gagal membaca tipe link index {i} (EN_getlinktype): {}",
                        self.last_error(c_lt)
                    ));
                }
                let pipe_len = if ltype <= EN_PIPE {
                    let mut len = 0.0f64;
                    let c_len = unsafe { ffi::EN_getlinkvalue(self.handle, i, EN_LENGTH, &mut len) };
                    if c_len != 0 {
                        return Err(format!(
                            "Gagal membaca panjang pipa index {i} (EN_LENGTH): {}",
                            self.last_error(c_len)
                        ));
                    }
                    has_any_pipe = true;
                    len
                } else {
                    0.0
                };
                buf[buf.len() - 1] = 0;
                let id = unsafe { CStr::from_ptr(buf.as_ptr()) }
                    .to_string_lossy()
                    .into_owned();
                link_ids.push(id);
                link_pipe_len.push(pipe_len);
                link_is_pump.push(ltype == EN_PUMP);
            }

            // Build shared ID->index maps ONCE for all EPS timesteps (eliminates millions of per-step String clones)
            let node_index: Arc<HashMap<String, usize>> = Arc::new(
                node_ids
                    .iter()
                    .enumerate()
                    .map(|(i, id)| (id.clone(), i))
                    .collect(),
            );
            let link_index: Arc<HashMap<String, usize>> = Arc::new(
                link_ids
                    .iter()
                    .enumerate()
                    .map(|(i, id)| (id.clone(), i))
                    .collect(),
            );

            let code = unsafe { ffi::EN_openH(self.handle) };
            if code != 0 {
                return Err(self.last_error(code));
            }
            let _hyd_guard = HydGuard(self.handle);
            let code = unsafe { ffi::EN_initH(self.handle, EN_SAVE) };
            if code != 0 {
                return Err(self.last_error(code));
            }

            let mut steps: Vec<SimulationStep> = Vec::new();
            let mut warnings: Vec<String> = Vec::new();

            let mut min_pressure = f64::INFINITY;
            let mut max_pressure = f64::NEG_INFINITY;
            let mut min_head = f64::INFINITY;
            let mut max_head = f64::NEG_INFINITY;
            let mut min_demand = f64::INFINITY;
            let mut max_demand = f64::NEG_INFINITY;
            let mut min_quality = f64::INFINITY;
            let mut max_quality = f64::NEG_INFINITY;
            let mut min_flow = f64::INFINITY;
            let mut max_flow = f64::NEG_INFINITY;
            let mut min_velocity = f64::INFINITY;
            let mut max_velocity = f64::NEG_INFINITY;
            let mut min_headloss = f64::INFINITY;
            let mut max_headloss = f64::NEG_INFINITY;
            let mut max_demand_deficit = 0.0f64;
            let mut max_node_leakage = 0.0f64;
            let mut max_link_leakage = 0.0f64;
            let mut max_pump_energy_kw = 0.0f64;

            let mut hyd_truncated = true;
            for _ in 0..max_steps {
                let mut t: c_long = 0;
                let h_code = unsafe { ffi::EN_runH(self.handle, &mut t) };
                if h_code > 100 {
                    return Err(self.last_error(h_code));
                }
                if h_code > 0 && h_code <= 100 && warnings.len() < 40 {
                    warnings.push(format!(
                        "{} — {}",
                        SimulationResults::format_time(t as i64),
                        self.last_error(h_code)
                    ));
                }

                let mut node_vals = Vec::with_capacity(node_ids.len());
                for (idx0, id) in node_ids.iter().enumerate() {
                    let idx = (idx0 + 1) as i32;
                    let mut p = 0.0f64;
                    let mut h = 0.0f64;
                    let mut d = 0.0f64;
                    let mut deficit = 0.0f64;
                    let mut n_leak = 0.0f64;
                    let (cp, ch, cd) = unsafe {
                        (
                            ffi::EN_getnodevalue(self.handle, idx, EN_PRESSURE, &mut p),
                            ffi::EN_getnodevalue(self.handle, idx, EN_HEAD, &mut h),
                            ffi::EN_getnodevalue(self.handle, idx, EN_DEMAND, &mut d),
                        )
                    };
                    if let Some(err_code) = [cp, ch, cd].into_iter().find(|&c| c != 0) {
                        return Err(format!(
                            "Gagal membaca hasil hidrolik node '{id}' @ {}: {}",
                            SimulationResults::format_time(t as i64),
                            self.last_error(err_code)
                        ));
                    }
                    // Official OWA-EPANET 2.3 node diagnostics (PDA deficit & FAVAD leakage)
                    let _ = unsafe { ffi::EN_getnodevalue(self.handle, idx, EN_DEMANDDEFICIT, &mut deficit) };
                    let _ = unsafe { ffi::EN_getnodevalue(self.handle, idx, EN_LEAKAGEFLOW, &mut n_leak) };
                    if !deficit.is_finite() { deficit = 0.0; }
                    if !n_leak.is_finite() { n_leak = 0.0; }
                    max_demand_deficit = max_demand_deficit.max(deficit.max(0.0));
                    max_node_leakage = max_node_leakage.max(n_leak.abs());

                    // Exclude Reservoirs & Tanks from Pressure/Head/Demand legend stats when Junctions exist
                    let include_in_stats = !has_any_junction || node_is_junction[idx0];
                    if include_in_stats {
                        min_pressure = min_pressure.min(p);
                        max_pressure = max_pressure.max(p);
                        min_head = min_head.min(h);
                        max_head = max_head.max(h);
                        min_demand = min_demand.min(d.abs());
                        max_demand = max_demand.max(d.abs());
                    }
                    node_vals.push(NodeStepResult {
                        pressure: p,
                        head: h,
                        demand: d,
                        quality: 0.0,
                        demand_deficit: deficit,
                        leakage: n_leak,
                    });
                }

                let mut link_vals = Vec::with_capacity(link_ids.len());
                for (idx0, id) in link_ids.iter().enumerate() {
                    let idx = (idx0 + 1) as i32;
                    let mut q = 0.0f64;
                    let mut v = 0.0f64;
                    let mut hl = 0.0f64;
                    let mut st = 0.0f64;
                    let (cq, cv, chl, cst) = unsafe {
                        (
                            ffi::EN_getlinkvalue(self.handle, idx, EN_FLOW, &mut q),
                            ffi::EN_getlinkvalue(self.handle, idx, EN_VELOCITY, &mut v),
                            ffi::EN_getlinkvalue(self.handle, idx, EN_HEADLOSS, &mut hl),
                            ffi::EN_getlinkvalue(self.handle, idx, EN_STATUS, &mut st),
                        )
                    };
                    if let Some(err_code) = [cq, cv, chl, cst].into_iter().find(|&c| c != 0) {
                        return Err(format!(
                            "Gagal membaca hasil hidrolik link '{id}' @ {}: {}",
                            SimulationResults::format_time(t as i64),
                            self.last_error(err_code)
                        ));
                    }
                    // Official OWA-EPANET 2.3 link diagnostics (FAVAD pipe leakage, pump energy & state)
                    let mut l_leak = 0.0f64;
                    let _ = unsafe { ffi::EN_getlinkvalue(self.handle, idx, EN_LINK_LEAKAGE, &mut l_leak) };
                    if !l_leak.is_finite() { l_leak = 0.0; }
                    max_link_leakage = max_link_leakage.max(l_leak.abs());

                    let (energy_kw, pump_state) = if link_is_pump[idx0] {
                        let mut en = 0.0f64;
                        let mut ps = 0.0f64;
                        let _ = unsafe { ffi::EN_getlinkvalue(self.handle, idx, EN_ENERGY, &mut en) };
                        let _ = unsafe { ffi::EN_getlinkvalue(self.handle, idx, EN_PUMP_STATE, &mut ps) };
                        if !en.is_finite() { en = 0.0; }
                        max_pump_energy_kw = max_pump_energy_kw.max(en.max(0.0));
                        (en, ps.round() as i32)
                    } else {
                        (0.0, -1)
                    };

                    // EPANET's EN_HEADLOSS returns total headloss across the link (m or ft).
                    // Match EPANET's output.c convention: convert pipes to unit headloss
                    // (m/km in SI or ft/kft in US = 1000 * h / L), while pumps & valves keep total headloss.
                    let pipe_len = link_pipe_len[idx0];
                    if pipe_len > 0.0 {
                        hl = hl * 1000.0 / pipe_len;
                    }
                    min_flow = min_flow.min(q.abs());
                    max_flow = max_flow.max(q.abs());
                    min_velocity = min_velocity.min(v.abs());
                    max_velocity = max_velocity.max(v.abs());
                    if !has_any_pipe || pipe_len > 0.0 {
                        min_headloss = min_headloss.min(hl.abs());
                        max_headloss = max_headloss.max(hl.abs());
                    }
                    link_vals.push(LinkStepResult {
                        flow: q,
                        velocity: v,
                        headloss: hl,
                        status: st.round() as i32,
                        leakage: l_leak,
                        energy_kw,
                        pump_state,
                    });
                }

                steps.push(SimulationStep {
                    time_sec: t as i64,
                    nodes: StepMap::from_shared(Arc::clone(&node_index), node_vals),
                    links: StepMap::from_shared(Arc::clone(&link_index), link_vals),
                });

                let mut tstep: c_long = 0;
                let n_code = unsafe { ffi::EN_nextH(self.handle, &mut tstep) };
                if n_code > 100 {
                    return Err(format!(
                        "Error EN_nextH @ {}: {}",
                        SimulationResults::format_time(t as i64),
                        self.last_error(n_code)
                    ));
                }
                if n_code > 0 && warnings.len() < 40 {
                    warnings.push(format!(
                        "{} — EN_nextH: {}",
                        SimulationResults::format_time(t as i64),
                        self.last_error(n_code)
                    ));
                }
                if tstep == 0 {
                    hyd_truncated = false;
                    break;
                }
            }
            if hyd_truncated {
                warnings.push(format!(
                    "Peringatan: Simulasi hidrolik mencapai batas maksimum {max_steps} langkah dan dihentikan agar memori tetap aman."
                ));
            }
            drop(_hyd_guard);

            let mut q_truncated_flag = false;
            if quality_type == QualityType::None {
                // Transfer hydraulic results from hydfile into the binary output file so EN_report()
                // has saved results and never triggers EPANET Error 106 ("no results saved to report on").
                let sh = unsafe { ffi::EN_saveH(self.handle) };
                if sh > 100 {
                    return Err(format!("Gagal menyimpan hasil hidraulis (EN_saveH): {}", self.last_error(sh)));
                } else if sh > 0 && warnings.len() < 48 {
                    warnings.push(format!("EN_saveH warning: {}", self.last_error(sh)));
                }
            } else {
                let q_open = unsafe { ffi::EN_openQ(self.handle) };
                if q_open > 100 {
                    return Err(format!("Gagal membuka solver kualitas air (EN_openQ): {}", self.last_error(q_open)));
                }
                let _qual_guard = QualGuard(self.handle);
                if q_open > 0 && warnings.len() < 48 {
                    warnings.push(format!("EN_openQ warning: {}", self.last_error(q_open)));
                }
                let q_init = unsafe { ffi::EN_initQ(self.handle, EN_SAVE) };
                if q_init > 100 {
                    return Err(format!("Gagal inisialisasi solver kualitas air (EN_initQ): {}", self.last_error(q_init)));
                }
                if q_init > 0 && warnings.len() < 48 {
                    warnings.push(format!("EN_initQ warning: {}", self.last_error(q_init)));
                }

                let mut step_cursor = 0usize;
                let max_q_steps = max_steps.saturating_mul(2).min(100_000);
                let mut q_truncated = true;
                for _ in 0..max_q_steps {
                    let mut t: c_long = 0;
                    let qr = unsafe { ffi::EN_runQ(self.handle, &mut t) };
                    if qr > 100 {
                        return Err(format!(
                            "Error EN_runQ @ {}: {}",
                            SimulationResults::format_time(t as i64),
                            self.last_error(qr)
                        ));
                    }
                    if qr > 0 && warnings.len() < 48 {
                        warnings.push(format!(
                            "{} — EN_runQ: {}",
                            SimulationResults::format_time(t as i64),
                            self.last_error(qr)
                        ));
                    }
                    let t_i64 = t as i64;
                    while step_cursor < steps.len() && steps[step_cursor].time_sec < t_i64 {
                        step_cursor += 1;
                    }
                    if let Some(st) = steps.get_mut(step_cursor).filter(|s| s.time_sec == t_i64) {
                        for (idx0, id) in node_ids.iter().enumerate() {
                            let mut qv = 0.0f64;
                            let cq = unsafe {
                                ffi::EN_getnodevalue(
                                    self.handle,
                                    (idx0 + 1) as i32,
                                    EN_QUALITY,
                                    &mut qv,
                                )
                            };
                            if cq != 0 {
                                return Err(format!(
                                    "Gagal membaca kualitas air node '{id}' @ {}: {}",
                                    SimulationResults::format_time(t_i64),
                                    self.last_error(cq)
                                ));
                            }
                            min_quality = min_quality.min(qv.abs());
                            max_quality = max_quality.max(qv.abs());
                            if let Some(nr) = st.nodes.get_index_mut(idx0) {
                                nr.quality = qv;
                            }
                        }
                        step_cursor += 1;
                    }
                    let mut tstep: c_long = 0;
                    let qn = unsafe { ffi::EN_nextQ(self.handle, &mut tstep) };
                    if qn > 100 {
                        return Err(format!(
                            "Error EN_nextQ @ {}: {}",
                            SimulationResults::format_time(t as i64),
                            self.last_error(qn)
                        ));
                    }
                    if qn > 0 && warnings.len() < 48 {
                        warnings.push(format!(
                            "{} — EN_nextQ: {}",
                            SimulationResults::format_time(t as i64),
                            self.last_error(qn)
                        ));
                    }
                    if tstep == 0 {
                        q_truncated = false;
                        break;
                    }
                }
                if q_truncated {
                    q_truncated_flag = true;
                    if warnings.len() < 48 {
                        warnings.push(format!("Peringatan: Simulasi kualitas air mencapai batas maksimum {max_q_steps} langkah."));
                    }
                }
                drop(_qual_guard);
            }

            if !min_pressure.is_finite() { min_pressure = 0.0; max_pressure = 1.0; }
            if !min_head.is_finite() { min_head = 0.0; max_head = 1.0; }
            if !min_demand.is_finite() { min_demand = 0.0; max_demand = 1.0; }
            if !min_quality.is_finite() { min_quality = 0.0; max_quality = 1.0; }
            if !min_flow.is_finite() { min_flow = 0.0; max_flow = 1.0; }
            if !min_velocity.is_finite() { min_velocity = 0.0; max_velocity = 1.0; }
            if !min_headloss.is_finite() { min_headloss = 0.0; max_headloss = 1.0; }

            let completion = if hyd_truncated || q_truncated_flag {
                SimulationCompletion::Truncated
            } else {
                SimulationCompletion::Completed
            };

            Ok(SimulationResults {
                completion,
                units,
                quality_type,
                steps,
                warnings,
                report_text: String::new(),
                min_pressure,
                max_pressure,
                min_head,
                max_head,
                min_demand,
                max_demand,
                min_quality,
                max_quality,
                min_flow,
                max_flow,
                min_velocity,
                max_velocity,
                min_headloss,
                max_headloss,
                max_demand_deficit,
                max_node_leakage,
                max_link_leakage,
                max_pump_energy_kw,
                elapsed_ms: 0,
            })
        }
    }

    #[cfg(not(epanet_stub))]
    fn last_error(&self, code: i32) -> String {
        let mut buf: [c_char; 256] = [0; 256];
        let err_code = unsafe { ffi::EN_geterror(code, buf.as_mut_ptr(), 255) };
        if err_code == 0 {
            buf[buf.len() - 1] = 0;
            let msg = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy();
            format!("EPANET {code}: {msg}")
        } else {
            format!("EPANET error {code}")
        }
    }
}

impl Drop for EpanetProject {
    fn drop(&mut self) {
        #[cfg(not(epanet_stub))]
        if !self.handle.is_null() {
            unsafe {
                ffi::EN_close(self.handle);
                ffi::EN_deleteproject(self.handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    #[cfg(not(epanet_stub))]
    fn test_pipe_headloss_reported_as_unit_headloss() {
        let inp = "[TITLE]
Unit Headloss Check
[JUNCTIONS]
J1 0.0 10.0
[RESERVOIRS]
R1 50.0
[PIPES]
P1 R1 J1 500.0 150.0 100.0 0.0 Open
[OPTIONS]
Units LPS
Headloss H-W
[TIMES]
Duration 0:00
[END]
";
        let mut f = tempfile::NamedTempFile::new().expect("temp inp file");
        f.write_all(inp.as_bytes()).expect("write inp");
        let path_str = f.path().to_string_lossy().to_string();

        let res = run_inp_simulation(&path_str, QualityType::None).expect("simulation must succeed");
        let st = res.steps.first().expect("must have step 0");
        let h_r1 = st.nodes["R1"].head;
        let h_j1 = st.nodes["J1"].head;
        let expected_unit_hl = (h_r1 - h_j1).abs() * 1000.0 / 500.0;
        let actual_hl = st.links["P1"].headloss.abs();
        assert!(
            (actual_hl - expected_unit_hl).abs() < 1e-3,
            "expected unit headloss ~{expected_unit_hl:.4} m/km, got {actual_hl:.4}"
        );
        assert!(expected_unit_hl > 1.0, "sanity check: non-trivial headloss");
    }

    #[test]
    #[cfg(not(epanet_stub))]
    fn test_water_quality_age_aligned_with_hydraulic_steps() {
        let inp = "[TITLE]
WQ Age Alignment Check
[JUNCTIONS]
J1 0.0 5.0
[RESERVOIRS]
R1 50.0
[PIPES]
P1 R1 J1 500.0 150.0 100.0 0.0 Open
[OPTIONS]
Units LPS
Headloss H-W
Quality Age
[TIMES]
Duration 4:00
Hydraulic Timestep 1:00
Quality Timestep 0:05
[END]
";
        let mut f = tempfile::NamedTempFile::new().expect("temp inp file");
        f.write_all(inp.as_bytes()).expect("write inp");
        let path_str = f.path().to_string_lossy().to_string();

        let res = run_inp_simulation(&path_str, QualityType::Age).expect("WQ simulation must succeed");
        assert_eq!(res.steps.len(), 5, "4h EPS at 1h step should have 5 steps (00:00..04:00)");
        // At t=0 age is 0; at later steps water age at J1 should be positive and bounded.
        assert!(res.steps[0].nodes["J1"].quality.abs() < 1e-6);
        assert!(res.steps[4].nodes["J1"].quality > 0.0);
        // min/max quality must match recorded step values (no transient pollution).
        let recorded_max = res
            .steps
            .iter()
            .flat_map(|s| s.nodes.values().map(|n| n.quality.abs()))
            .fold(0.0f64, f64::max);
        assert!((res.max_quality - recorded_max).abs() < 1e-6);
    }

    #[test]
    #[cfg(not(epanet_stub))]
    fn test_epanet23_pda_demand_deficit_and_pump_energy() {
        // Real OWA-EPANET 2.3 C solver PDA + Pump test:
        // R1 (head 10 m) -> Pump PMP1 (curve C1: 0->20m, 10->15m, 20->0m) -> J1 (elev 20 m, demand 10 LPS)
        // Required Pressure = 20 m, Minimum Pressure = 0 m -> J1 pressure < 20 m => EPANET 2.3 reports positive EN_DEMANDDEFICIT & EN_ENERGY.
        let inp = "[TITLE]
EPANET 2.3 PDA and Pump Energy Check
[JUNCTIONS]
J1 20.0 10.0
[RESERVOIRS]
R1 10.0
[PUMPS]
PMP1 R1 J1 HEAD C1
[CURVES]
C1 0.0 20.0
C1 10.0 15.0
C1 20.0 0.0
[OPTIONS]
Units LPS
Headloss H-W
Demand Model PDA
Minimum Pressure 0.0
Required Pressure 20.0
Pressure Exponent 0.5
[TIMES]
Duration 0:00
[END]
";
        let mut f = tempfile::NamedTempFile::new().expect("temp inp file");
        f.write_all(inp.as_bytes()).expect("write inp");
        let path_str = f.path().to_string_lossy().to_string();

        let res = run_inp_simulation(&path_str, QualityType::None).expect("EPANET 2.3 PDA simulation must succeed");
        let st = res.steps.first().expect("step 0");
        let j1 = &st.nodes["J1"];
        let pmp = &st.links["PMP1"];
        assert!(j1.demand_deficit > 0.0, "EPANET 2.3 PDA must report positive EN_DEMANDDEFICIT, got {}", j1.demand_deficit);
        assert!(res.max_demand_deficit > 0.0);
        assert!(pmp.energy_kw > 0.0, "EPANET 2.3 must report positive pump EN_ENERGY, got {}", pmp.energy_kw);
        assert!(res.max_pump_energy_kw > 0.0);
        assert_eq!(pmp.pump_state, 3, "Pump should be in EN_PUMP_OPEN (3) state");
    }

    #[test]
    #[cfg(not(epanet_stub))]
    fn test_relative_elevation_affects_epanet23_hydraulic_pressure() {
        use crate::io::inp::export_inp_str;
        use crate::model::network::{Link, NetworkModel, Node};

        // Arrange: Reservoir at Ground 50m + Rel 10m (Total Head = 60m) feeding 3 zero-demand junctions
        // at identical Ground Elevation 20m but different Relative Elevations:
        //   J_BURIED:  Rel = -2.0 m -> Actual Elev = 18.0 m -> Static Pressure = 42.0 m
        //   J_GROUND:  Rel =  0.0 m -> Actual Elev = 20.0 m -> Static Pressure = 40.0 m
        //   J_FLOOR2:  Rel = +5.0 m -> Actual Elev = 25.0 m -> Static Pressure = 35.0 m
        let mut model = NetworkModel::default();
        let mut r1 = Node::new_reservoir("R1".into(), 0.0, 0.0);
        r1.elevation = 50.0;
        r1.relative_elevation = 10.0;

        let mut j_buried = Node::new_junction("J_BURIED".into(), 50.0, 0.0);
        j_buried.elevation = 20.0;
        j_buried.relative_elevation = -2.0;
        j_buried.base_demand = 0.0;

        let mut j_ground = Node::new_junction("J_GROUND".into(), 100.0, 0.0);
        j_ground.elevation = 20.0;
        j_ground.relative_elevation = 0.0;
        j_ground.base_demand = 0.0;

        let mut j_floor2 = Node::new_junction("J_FLOOR2".into(), 100.0, 10.0);
        j_floor2.elevation = 20.0;
        j_floor2.relative_elevation = 5.0;
        j_floor2.base_demand = 0.0;

        model.nodes.extend([r1, j_buried, j_ground, j_floor2]);
        model.links.push(Link::new_pipe("P1".into(), "R1".into(), "J_BURIED".into(), 50.0));
        model.links.push(Link::new_pipe("P2".into(), "J_BURIED".into(), "J_GROUND".into(), 50.0));
        model.links.push(Link::new_pipe("P3".into(), "J_GROUND".into(), "J_FLOOR2".into(), 10.0));
        model.options.duration = "0:00".into();

        // Act: Export INP and run real OWA-EPANET 2.3 C engine
        let inp_text = export_inp_str(&model, true);
        let mut f = tempfile::NamedTempFile::new().expect("temp inp file");
        f.write_all(inp_text.as_bytes()).expect("write inp");
        let path_str = f.path().to_string_lossy().to_string();
        let res = run_inp_simulation(&path_str, QualityType::None).expect("EPANET simulation must succeed");

        // Assert: Hydrostatic pressures match exact (Head - (Ground + Relative))!
        let st = res.steps.first().expect("step 0");
        assert!((st.nodes["J_BURIED"].pressure - 42.0).abs() < 0.05, "Buried junction pressure should be ~42.0 m, got {}", st.nodes["J_BURIED"].pressure);
        assert!((st.nodes["J_GROUND"].pressure - 40.0).abs() < 0.05, "Ground junction pressure should be ~40.0 m, got {}", st.nodes["J_GROUND"].pressure);
        assert!((st.nodes["J_FLOOR2"].pressure - 35.0).abs() < 0.05, "Elevated (+5m) junction pressure should be ~35.0 m, got {}", st.nodes["J_FLOOR2"].pressure);
    }
}
