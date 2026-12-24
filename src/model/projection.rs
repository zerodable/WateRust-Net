use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

const EARTH_RADIUS_M: f64 = 6_378_137.0;
const MAX_MERC_LAT: f64 = 85.051_128_78;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapProjection {
    LocalXY,
    Wgs84LonLat,
    WebMercator3857,
    Utm { zone: u8, south: bool },
}

impl Default for MapProjection {
    fn default() -> Self {
        Self::Wgs84LonLat
    }
}

impl MapProjection {
    pub fn label(self) -> String {
        match self {
            Self::LocalXY => "Local XY (Anchor Lat/Lon)".into(),
            Self::Wgs84LonLat => "WGS84 Lon/Lat (EPSG:4326)".into(),
            Self::WebMercator3857 => "Web Mercator (EPSG:3857)".into(),
            Self::Utm { zone, south } => {
                let hemi = if south { "S" } else { "N" };
                format!("UTM Zone {zone}{hemi} (WGS84)")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct GeoConfig {
    pub projection: MapProjection,
    pub anchor_lat: f64,
    pub anchor_lon: f64,
    pub anchor_world_x: f64,
    pub anchor_world_y: f64,
    pub meters_per_unit: f64,
}

impl Default for GeoConfig {
    fn default() -> Self {
        Self {
            projection: MapProjection::Wgs84LonLat,
            anchor_lat: -7.0051,
            anchor_lon: 110.4381,
            anchor_world_x: 540.0,
            anchor_world_y: 350.0,
            meters_per_unit: 1.0,
        }
    }
}

impl GeoConfig {
    pub fn world_to_latlon(&self, wx: f64, wy: f64) -> (f64, f64) {
        match self.projection {
            MapProjection::Wgs84LonLat => (wy.clamp(-MAX_MERC_LAT, MAX_MERC_LAT), wx),
            MapProjection::WebMercator3857 => mercator_to_latlon(wx, wy),
            MapProjection::Utm { zone, south } => utm_to_latlon(wx, wy, zone, south),
            MapProjection::LocalXY => {
                let (ax, ay) = latlon_to_mercator(self.anchor_lat, self.anchor_lon);
                let cos_lat = (self.anchor_lat.to_radians().cos()).abs().max(0.05);
                let scale = self.meters_per_unit.max(1e-4) / cos_lat;
                let mx = ax + (wx - self.anchor_world_x) * scale;
                let my = ay + (wy - self.anchor_world_y) * scale;
                mercator_to_latlon(mx, my)
            }
        }
    }

    pub fn latlon_to_world(&self, lat: f64, lon: f64) -> (f64, f64) {
        match self.projection {
            MapProjection::Wgs84LonLat => (lon, lat),
            MapProjection::WebMercator3857 => latlon_to_mercator(lat, lon),
            MapProjection::Utm { zone, south } => latlon_to_utm(lat, lon, zone, south),
            MapProjection::LocalXY => {
                let (ax, ay) = latlon_to_mercator(self.anchor_lat, self.anchor_lon);
                let (mx, my) = latlon_to_mercator(lat, lon);
                let cos_lat = (self.anchor_lat.to_radians().cos()).abs().max(0.05);
                let scale = self.meters_per_unit.max(1e-4) / cos_lat;
                let wx = self.anchor_world_x + (mx - ax) / scale;
                let wy = self.anchor_world_y + (my - ay) / scale;
                (wx, wy)
            }
        }
    }

    pub fn auto_detect_from_bounds(&mut self, min_x: f64, min_y: f64, max_x: f64, max_y: f64) {
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;
        if min_x >= -180.0
            && max_x <= 180.0
            && min_y >= -90.0
            && max_y <= 90.0
            && (max_x - min_x) < 10.0
            && (max_y - min_y) < 10.0
            && (cx.abs() > 1.0 || cy.abs() > 1.0)
        {
            self.projection = MapProjection::Wgs84LonLat;
        } else if min_x >= 100_000.0
            && max_x <= 900_000.0
            && min_y >= 0.0
            && max_y <= 10_000_000.0
        {
            if !matches!(self.projection, MapProjection::Utm { .. }) {
                let is_south = cy >= 5_000_000.0;
                self.projection = MapProjection::Utm {
                    zone: 49,
                    south: is_south,
                };
            }
        } else if cx.abs() > 1_000_000.0 || cy.abs() > 1_000_000.0 {
            self.projection = MapProjection::WebMercator3857;
        } else {
            self.projection = MapProjection::LocalXY;
            self.anchor_world_x = cx;
            self.anchor_world_y = cy;
        }
    }
}

pub fn latlon_to_mercator(lat: f64, lon: f64) -> (f64, f64) {
    let lat_c = lat.clamp(-MAX_MERC_LAT, MAX_MERC_LAT);
    let x = EARTH_RADIUS_M * lon.to_radians();
    let y = EARTH_RADIUS_M * ((PI / 4.0) + lat_c.to_radians() / 2.0).tan().ln();
    (x, y)
}

pub fn mercator_to_latlon(mx: f64, my: f64) -> (f64, f64) {
    let lon = (mx / EARTH_RADIUS_M).to_degrees();
    let lat = (2.0 * (my / EARTH_RADIUS_M).exp().atan() - PI / 2.0).to_degrees();
    (lat.clamp(-MAX_MERC_LAT, MAX_MERC_LAT), lon)
}

pub fn latlon_to_tile_f64(lat: f64, lon: f64, zoom: u8) -> (f64, f64) {
    let n = (1u64 << zoom.min(30)) as f64;
    let lat_rad = lat.clamp(-MAX_MERC_LAT, MAX_MERC_LAT).to_radians();
    let x = (lon + 180.0) / 360.0 * n;
    let y = (1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / PI) * 0.5 * n;
    (x, y)
}

pub fn tile_to_latlon(tx: f64, ty: f64, zoom: u8) -> (f64, f64) {
    let n = (1u64 << zoom.min(30)) as f64;
    let lon = tx / n * 360.0 - 180.0;
    let lat_rad = (PI * (1.0 - 2.0 * ty / n)).sinh().atan();
    (lat_rad.to_degrees(), lon)
}

pub fn utm_to_latlon(easting: f64, northing: f64, zone: u8, south: bool) -> (f64, f64) {
    let a = 6_378_137.0_f64;
    let f = 1.0 / 298.257_223_563;
    let e2 = f * (2.0 - f);
    let ep2 = e2 / (1.0 - e2);
    let k0 = 0.9996;

    let x = easting - 500_000.0;
    let y = if south { northing - 10_000_000.0 } else { northing };

    let m = y / k0;
    let mu = m / (a * (1.0 - e2 / 4.0 - 3.0 * e2 * e2 / 64.0 - 5.0 * e2 * e2 * e2 / 256.0));

    let e1 = (1.0 - (1.0 - e2).sqrt()) / (1.0 + (1.0 - e2).sqrt());
    let j1 = 3.0 * e1 / 2.0 - 27.0 * e1.powi(3) / 32.0;
    let j2 = 21.0 * e1.powi(2) / 16.0 - 55.0 * e1.powi(4) / 32.0;
    let j3 = 151.0 * e1.powi(3) / 96.0;
    let j4 = 1097.0 * e1.powi(4) / 512.0;

    let fp = mu
        + j1 * (2.0 * mu).sin()
        + j2 * (4.0 * mu).sin()
        + j3 * (6.0 * mu).sin()
        + j4 * (8.0 * mu).sin();

    let sin_fp = fp.sin();
    let cos_fp = fp.cos();
    let tan_fp = fp.tan();

    let c1 = ep2 * cos_fp * cos_fp;
    let t1 = tan_fp * tan_fp;
    let n1 = a / (1.0 - e2 * sin_fp * sin_fp).sqrt();
    let r1 = a * (1.0 - e2) / (1.0 - e2 * sin_fp * sin_fp).powf(1.5);
    let d = x / (n1 * k0);

    let q1 = n1 * tan_fp / r1;
    let q2 = d * d / 2.0;
    let q3 = (5.0 + 3.0 * t1 + 10.0 * c1 - 4.0 * c1 * c1 - 9.0 * ep2) * d.powi(4) / 24.0;
    let q4 = (61.0 + 90.0 * t1 + 298.0 * c1 + 45.0 * t1 * t1 - 252.0 * ep2 - 3.0 * c1 * c1)
        * d.powi(6)
        / 720.0;
    let lat = (fp - q1 * (q2 - q3 + q4)).to_degrees();

    let q5 = d;
    let q6 = (1.0 + 2.0 * t1 + c1) * d.powi(3) / 6.0;
    let q7 = (5.0 - 2.0 * c1 + 28.0 * t1 - 3.0 * c1 * c1 + 8.0 * ep2 + 24.0 * t1 * t1)
        * d.powi(5)
        / 120.0;
    let lon0 = ((zone.clamp(1, 60) as f64) - 1.0) * 6.0 - 180.0 + 3.0;
    let lon = lon0 + ((q5 - q6 + q7) / cos_fp.max(1e-9)).to_degrees();

    (lat.clamp(-MAX_MERC_LAT, MAX_MERC_LAT), lon)
}

pub fn latlon_to_utm(lat: f64, lon: f64, zone: u8, south: bool) -> (f64, f64) {
    let a = 6_378_137.0_f64;
    let f = 1.0 / 298.257_223_563;
    let e2 = f * (2.0 - f);
    let ep2 = e2 / (1.0 - e2);
    let k0 = 0.9996;

    let phi = lat.clamp(-80.0, 84.0).to_radians();
    let lam = lon.to_radians();
    let lon0 = (((zone.clamp(1, 60) as f64) - 1.0) * 6.0 - 180.0 + 3.0).to_radians();

    let sin_p = phi.sin();
    let cos_p = phi.cos();
    let tan_p = phi.tan();

    let n = a / (1.0 - e2 * sin_p * sin_p).sqrt();
    let t = tan_p * tan_p;
    let c = ep2 * cos_p * cos_p;
    let aa = cos_p * (lam - lon0);

    let m = a
        * ((1.0 - e2 / 4.0 - 3.0 * e2 * e2 / 64.0 - 5.0 * e2.powi(3) / 256.0) * phi
            - (3.0 * e2 / 8.0 + 3.0 * e2 * e2 / 32.0 + 45.0 * e2.powi(3) / 1024.0)
                * (2.0 * phi).sin()
            + (15.0 * e2 * e2 / 256.0 + 45.0 * e2.powi(3) / 1024.0) * (4.0 * phi).sin()
            - (35.0 * e2.powi(3) / 3072.0) * (6.0 * phi).sin());

    let easting = 500_000.0
        + k0 * n
            * (aa
                + (1.0 - t + c) * aa.powi(3) / 6.0
                + (5.0 - 18.0 * t + t * t + 72.0 * c - 58.0 * ep2) * aa.powi(5) / 120.0);

    let mut northing = k0
        * (m + n
            * tan_p
            * (aa * aa / 2.0
                + (5.0 - t + 9.0 * c + 4.0 * c * c) * aa.powi(4) / 24.0
                + (61.0 - 58.0 * t + t * t + 600.0 * c - 330.0 * ep2) * aa.powi(6) / 720.0));

    if south {
        northing += 10_000_000.0;
    }
    (easting, northing)
}


impl GeoConfig {
    /// Measure true ground distance in meters between two world points respecting CRS.
    pub fn distance_meters(&self, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
        match self.projection {
            MapProjection::Wgs84LonLat | MapProjection::WebMercator3857 => {
                let (lat1, lon1) = self.world_to_latlon(x1, y1);
                let (lat2, lon2) = self.world_to_latlon(x2, y2);
                haversine_meters(lat1, lon1, lat2, lon2)
            }
            MapProjection::Utm { .. } => ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt(),
            MapProjection::LocalXY => {
                ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt() * self.meters_per_unit.max(1e-4_f64)
            }
        }
    }

    /// Measure polyline length in the active EPANET network length units (meters for SI, feet for US).
    pub fn polyline_length_in_units(&self, pts: &[(f64, f64)], is_si: bool) -> f64 {
        let mut total_m = 0.0_f64;
        for w in pts.windows(2) {
            total_m += self.distance_meters(w[0].0, w[0].1, w[1].0, w[1].1);
        }
        if is_si {
            total_m
        } else {
            total_m * 3.280_839_895_f64
        }
    }
}

pub fn haversine_meters(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let r = 6_371_008.8_f64;
    let p1 = lat1.to_radians();
    let p2 = lat2.to_radians();
    let dp = (lat2 - lat1).to_radians();
    let dl = (lon2 - lon1).to_radians();
    let a = (dp * 0.5_f64).sin().powi(2) + p1.cos() * p2.cos() * (dl * 0.5_f64).sin().powi(2);
    let c = 2.0_f64 * a.sqrt().min(1.0_f64).asin();
    r * c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_utm_roundtrip_and_extreme_bounds_safe() {
        // Semarang, Indonesia (UTM Zone 49S)
        let (e, n) = latlon_to_utm(-6.9932, 110.4203, 49, true);
        let (lat, lon) = utm_to_latlon(e, n, 49, true);
        assert!((lat - (-6.9932)).abs() < 1e-4);
        assert!((lon - 110.4203).abs() < 1e-4);

        // Polar latitude must not produce NaN/Inf
        let (ep, np) = latlon_to_utm(90.0, 110.0, 49, false);
        assert!(ep.is_finite() && np.is_finite());

        // Extreme zoom must not overflow shift
        let (tx, ty) = latlon_to_tile_f64(-7.0, 110.4, 255);
        assert!(tx.is_finite() && ty.is_finite());
        let (rlat, rlon) = tile_to_latlon(tx, ty, 255);
        assert!(rlat.is_finite() && rlon.is_finite());
    }

    #[test]
    fn test_auto_detect_utm_north_near_equator() {
        let mut geo = GeoConfig::default();
        // Medan / Aceh UTM 47N (Northing ~395,000 m, < 1,000,000 m)
        geo.auto_detect_from_bounds(460_000.0, 390_000.0, 470_000.0, 400_000.0);
        assert!(matches!(geo.projection, MapProjection::Utm { south: false, .. }));
    }
}
