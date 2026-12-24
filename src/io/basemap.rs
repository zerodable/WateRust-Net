use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BasemapProvider {
    None,
    OsmStandard,
    GoogleStreets,
    GoogleSatellite,
    GoogleHybrid,
    GoogleTerrain,
    CartoLight,
    CartoDark,
}

impl Default for BasemapProvider {
    fn default() -> Self {
        Self::None
    }
}

impl BasemapProvider {
    pub fn all() -> &'static [BasemapProvider] {
        &[
            Self::None,
            Self::OsmStandard,
            Self::GoogleStreets,
            Self::GoogleSatellite,
            Self::GoogleHybrid,
            Self::GoogleTerrain,
            Self::CartoLight,
            Self::CartoDark,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None (Off)",
            Self::OsmStandard => "OpenStreetMap (OSM)",
            Self::GoogleStreets => "Google Maps (Streets)",
            Self::GoogleSatellite => "Google Satellite",
            Self::GoogleHybrid => "Google Hybrid (Sat + Roads)",
            Self::GoogleTerrain => "Google Terrain",
            Self::CartoLight => "CartoDB Positron (Light)",
            Self::CartoDark => "CartoDB Dark Matter",
        }
    }

    pub fn short_key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::OsmStandard => "osm",
            Self::GoogleStreets => "g_m",
            Self::GoogleSatellite => "g_s",
            Self::GoogleHybrid => "g_y",
            Self::GoogleTerrain => "g_p",
            Self::CartoLight => "carto_l",
            Self::CartoDark => "carto_d",
        }
    }

    pub fn tile_url(self, z: u8, x: u32, y: u32) -> Option<String> {
        let sub = (x + y) % 4;
        match self {
            Self::None => None,
            Self::OsmStandard => Some(format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png")),
            Self::GoogleStreets => Some(format!("https://mt{sub}.google.com/vt/lyrs=m&x={x}&y={y}&z={z}")),
            Self::GoogleSatellite => Some(format!("https://mt{sub}.google.com/vt/lyrs=s&x={x}&y={y}&z={z}")),
            Self::GoogleHybrid => Some(format!("https://mt{sub}.google.com/vt/lyrs=y&x={x}&y={y}&z={z}")),
            Self::GoogleTerrain => Some(format!("https://mt{sub}.google.com/vt/lyrs=p&x={x}&y={y}&z={z}")),
            Self::CartoLight => {
                let s = ['a', 'b', 'c', 'd'][sub as usize];
                Some(format!("https://{s}.basemaps.cartocdn.com/light_all/{z}/{x}/{y}.png"))
            }
            Self::CartoDark => {
                let s = ['a', 'b', 'c', 'd'][sub as usize];
                Some(format!("https://{s}.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}.png"))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub provider: BasemapProvider,
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

struct TileDecoded {
    key: TileKey,
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

struct TileJob {
    key: TileKey,
    url: String,
    disk_path: PathBuf,
}

pub struct TileManager {
    textures: HashMap<TileKey, TextureHandle>,
    last_used: HashMap<TileKey, u64>,
    access_tick: u64,
    in_flight: HashSet<TileKey>,
    failed: HashMap<TileKey, Instant>,
    rx: Receiver<Result<TileDecoded, TileKey>>,
    tx: Sender<Result<TileDecoded, TileKey>>,
    job_tx: Option<Sender<TileJob>>,
    cache_dir: PathBuf,
}

impl Default for TileManager {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        let cache_dir = crate::platform::app_temp_dir().join("waterust_net_tiles");
        let _ = std::fs::create_dir_all(&cache_dir);
        Self {
            textures: HashMap::new(),
            last_used: HashMap::new(),
            access_tick: 0,
            in_flight: HashSet::new(),
            failed: HashMap::new(),
            rx,
            tx,
            job_tx: None,
            cache_dir,
        }
    }
}

impl TileManager {
    const MAX_GPU_TILES: usize = 240;
    const EVICT_BATCH: usize = 64;
    const MAX_IN_FLIGHT: usize = 12;
    const FAILED_RETRY_SECS: u64 = 60;
    const WORKER_COUNT: usize = 4;

    pub fn clear_failed(&mut self) {
        self.failed.clear();
    }

    pub fn cached_count(&self) -> usize {
        self.textures.len()
    }

    fn ensure_workers(&mut self) -> &Sender<TileJob> {
        if self.job_tx.is_none() {
            let (jtx, jrx) = mpsc::channel::<TileJob>();
            let shared_rx = Arc::new(Mutex::new(jrx));
            let agent = ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(6))
                .timeout_read(Duration::from_secs(10))
                .user_agent("WateRustNet/0.16.1 (Desktop Hydraulic Studio; https://openstreetmap.org)")
                .build();

            for _ in 0..Self::WORKER_COUNT {
                let rx_clone = Arc::clone(&shared_rx);
                let tx_clone = self.tx.clone();
                let agent_clone = agent.clone();
                std::thread::spawn(move || {
                    const TILE_CACHE_TTL_SECS: u64 = 14 * 24 * 3600; // 14-day TTL
                    loop {
                        let job = {
                            let Ok(guard) = rx_clone.lock() else { break; };
                            match guard.recv() {
                                Ok(j) => j,
                                Err(_) => break,
                            }
                        };
                        let res = fetch_tile_job(&agent_clone, &job, TILE_CACHE_TTL_SECS);
                        if tx_clone.send(res).is_err() {
                            break;
                        }
                    }
                });
            }
            self.job_tx = Some(jtx);
        }
        self.job_tx.as_ref().expect("worker pool initialized")
    }

    pub fn poll(&mut self, ctx: &Context) {
        let mut uploaded = 0usize;
        while uploaded < 2 {
            let Ok(msg) = self.rx.try_recv() else { break; };
            match msg {
                Ok(decoded) => {
                    self.in_flight.remove(&decoded.key);
                    self.failed.remove(&decoded.key);
                    let img = ColorImage::from_rgba_unmultiplied(
                        [decoded.width, decoded.height],
                        &decoded.rgba,
                    );
                    let handle = ctx.load_texture(
                        format!(
                            "tile_{}_{}_{}_{}",
                            decoded.key.provider.short_key(),
                            decoded.key.z,
                            decoded.key.x,
                            decoded.key.y
                        ),
                        img,
                        TextureOptions::LINEAR,
                    );
                    if self.textures.len() >= Self::MAX_GPU_TILES {
                        // Evict least-recently-used textures (prioritizing off-zoom/off-provider first)
                        let mut candidates: Vec<(TileKey, bool, u64)> = self
                            .textures
                            .keys()
                            .map(|&k| {
                                let same_ctx = k.z == decoded.key.z && k.provider == decoded.key.provider;
                                let tick = self.last_used.get(&k).copied().unwrap_or(0);
                                (k, same_ctx, tick)
                            })
                            .collect();
                        candidates.sort_by_key(|&(_, same_ctx, tick)| (same_ctx, tick));
                        for (dk, _, _) in candidates.into_iter().take(Self::EVICT_BATCH) {
                            self.textures.remove(&dk);
                            self.last_used.remove(&dk);
                        }
                    }
                    self.access_tick = self.access_tick.wrapping_add(1);
                    self.last_used.insert(decoded.key, self.access_tick);
                    self.textures.insert(decoded.key, handle);
                    uploaded += 1;
                }
                Err(k) => {
                    self.in_flight.remove(&k);
                    self.failed.insert(k, Instant::now());
                }
            }
        }
        if uploaded > 0 || !self.in_flight.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    pub fn get_or_request(&mut self, key: TileKey) -> Option<&TextureHandle> {
        if self.textures.contains_key(&key) {
            self.access_tick = self.access_tick.wrapping_add(1);
            self.last_used.insert(key, self.access_tick);
            return self.textures.get(&key);
        }
        if let Some(&failed_at) = self.failed.get(&key) {
            if failed_at.elapsed().as_secs() < Self::FAILED_RETRY_SECS {
                return None;
            }
            self.failed.remove(&key);
        }
        if self.in_flight.contains(&key) || self.in_flight.len() >= Self::MAX_IN_FLIGHT {
            return None;
        }
        let Some(url) = key.provider.tile_url(key.z, key.x, key.y) else {
            return None;
        };

        let disk_path = self.cache_dir.join(format!(
            "{}_{}_{}_{}.tile",
            key.provider.short_key(),
            key.z,
            key.x,
            key.y
        ));

        self.in_flight.insert(key);
        let jtx = self.ensure_workers();
        if jtx.send(TileJob { key, url, disk_path }).is_err() {
            self.in_flight.remove(&key);
        }

        None
    }
}

fn fetch_tile_job(agent: &ureq::Agent, job: &TileJob, ttl_secs: u64) -> Result<TileDecoded, TileKey> {
    // 1. Try valid non-expired disk cache first
    let cached_fresh = std::fs::metadata(&job.disk_path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .map(|age| age.as_secs() < ttl_secs)
        .unwrap_or(false);

    if cached_fresh {
        if let Ok(cached) = std::fs::read(&job.disk_path) {
            if let Ok(img) = image::load_from_memory(&cached) {
                let rgba = img.to_rgba8();
                return Ok(TileDecoded {
                    key: job.key,
                    width: rgba.width() as usize,
                    height: rgba.height() as usize,
                    rgba: rgba.into_raw(),
                });
            } else {
                // Evict corrupted/HTML cached tile so it can be cleanly re-fetched
                let _ = std::fs::remove_file(&job.disk_path);
            }
        }
    }

    // 2. Download tile using shared pooled Agent, validate decode FIRST, and write atomically to cache
    if let Ok(resp) = agent.get(&job.url).call() {
        let mut buf = Vec::new();
        if resp
            .into_reader()
            .take(6 * 1024 * 1024)
            .read_to_end(&mut buf)
            .is_ok()
            && !buf.is_empty()
        {
            if let Ok(img) = image::load_from_memory(&buf) {
                if let Some(parent) = job.disk_path.parent() {
                    if let Ok(mut tmp) = tempfile::Builder::new()
                        .prefix(".tile_")
                        .suffix(".tmp")
                        .tempfile_in(parent)
                    {
                        use std::io::Write;
                        if tmp.write_all(&buf).is_ok() {
                            let _ = tmp.persist(&job.disk_path);
                        }
                    }
                }
                let rgba = img.to_rgba8();
                return Ok(TileDecoded {
                    key: job.key,
                    width: rgba.width() as usize,
                    height: rgba.height() as usize,
                    rgba: rgba.into_raw(),
                });
            }
        }
    }

    // 3. Offline fallback: if network failed after TTL expired, still serve stale valid cached tile
    if !cached_fresh {
        if let Ok(stale) = std::fs::read(&job.disk_path) {
            if let Ok(img) = image::load_from_memory(&stale) {
                let rgba = img.to_rgba8();
                return Ok(TileDecoded {
                    key: job.key,
                    width: rgba.width() as usize,
                    height: rgba.height() as usize,
                    rgba: rgba.into_raw(),
                });
            }
        }
    }
    Err(job.key)
}

/// Load a basemap tile as `RgbaImage` from the local disk cache (and optionally download if missing).
/// Used by background Print Studio 2D preview/export so online basemaps appear in exported sheets.
pub fn load_basemap_tile_rgba(
    provider: BasemapProvider,
    z: u8,
    x: u32,
    y: u32,
    fetch_if_missing: bool,
) -> Option<image::RgbaImage> {
    if provider == BasemapProvider::None {
        return None;
    }
    let cache_dir = std::env::temp_dir().join("waterust_net_tiles");
    let disk_path = cache_dir.join(format!("{}_{}_{}_{}.tile", provider.short_key(), z, x, y));
    if let Ok(bytes) = std::fs::read(&disk_path) {
        if let Ok(img) = image::load_from_memory(&bytes) {
            return Some(img.to_rgba8());
        }
    }
    if !fetch_if_missing {
        return None;
    }
    let url = provider.tile_url(z, x, y)?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(6))
        .user_agent("WateRustNet/0.16.1 (EPANET Hydraulic Modeling Studio)")
        .build();
    let resp = agent.get(&url).call().ok()?;
    let mut buf = Vec::new();
    resp.into_reader().take(6 * 1024 * 1024).read_to_end(&mut buf).ok()?;
    let img = image::load_from_memory(&buf).ok()?;
    let _ = std::fs::create_dir_all(&cache_dir);
    if let Ok(mut tmp) = tempfile::Builder::new()
        .prefix(".tile_")
        .suffix(".tmp")
        .tempfile_in(&cache_dir)
    {
        use std::io::Write;
        if tmp.write_all(&buf).is_ok() {
            let _ = tmp.persist(&disk_path);
        }
    }
    Some(img.to_rgba8())
}
