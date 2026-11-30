//! The hexagon grid of the coverage map.
//!
//! The arithmetic is the one of `CarMap.cells` and `hexAt` in the Android app (`CarMap.kt`), so that a place falls
//! in the same cell on every platform: the ground is cut into bands of one degree of latitude, each band has one
//! scale for longitude, and the cells are pointed-top hexagons with a corner radius in metres.

/// A cell of the grid: the latitude band (whole degrees) and the axial coordinates of the hexagon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellKey {
    pub band: i32,
    pub q: i64,
    pub r: i64,
}

/// Metres per degree of latitude; the same constants as `CarMap.kt`.
const METRES_PER_DEGREE_LAT: f64 = 110_570.0;
const METRES_PER_DEGREE_LON: f64 = 111_320.0;

/// Metres per degree of longitude in a band, taken at its middle.
fn metres_per_degree_lon(band: i32) -> f64 {
    METRES_PER_DEGREE_LON * (f64::from(band) + 0.5).to_radians().cos()
}

/// Kotlin's `roundToInt`: the nearest whole number, a tie towards positive infinity.
fn round_half_up(value: f64) -> f64 {
    let low = value.floor();
    if value - low >= 0.5 { low + 1.0 } else { low }
}

/// The cell with a corner radius of `radius_m` metres that holds a place.
pub fn cell_of(lat: f64, lon: f64, radius_m: f64) -> CellKey {
    let band = lat.floor() as i32;
    let x = lon * metres_per_degree_lon(band);
    let y = lat * METRES_PER_DEGREE_LAT;
    // The axial coordinates of the (pointed-top) hexagon, with the operations in the same order as `hexAt`.
    let q = (3f64.sqrt() / 3.0 * x - y / 3.0) / radius_m;
    let r = 2.0 / 3.0 * y / radius_m;
    let mut rq = round_half_up(q);
    let mut rr = round_half_up(r);
    let rs = round_half_up(-q - r);
    let dq = (rq - q).abs();
    let dr = (rr - r).abs();
    let ds = (rs - (-q - r)).abs();
    if dq > dr && dq > ds {
        rq = -rr - rs;
    } else if dr > ds {
        rr = -rq - rs;
    }
    CellKey { band, q: rq as i64, r: rr as i64 }
}

/// The centre of a cell as (latitude, longitude).
pub fn centre(key: CellKey, radius_m: f64) -> (f64, f64) {
    let x = radius_m * 3f64.sqrt() * (key.q as f64 + key.r as f64 / 2.0);
    let y = radius_m * 1.5 * key.r as f64;
    (y / METRES_PER_DEGREE_LAT, x / metres_per_degree_lon(key.band))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RADII: [f64; 3] = [250.0, 1000.0, 5000.0];

    #[test]
    fn a_centre_lies_in_its_own_cell() {
        // Places in the middle of their latitude band: a hexagon that crosses a whole degree can have its centre in
        // the neighbouring band (see `a_cell_on_a_band_edge_keeps_the_band_of_the_place`).
        for lat in [54.5, 55.25, 55.7, 56.4, 56.9, 57.6] {
            for lon in [7.6, 8.0, 9.5, 10.123456, 12.6, 15.4] {
                for radius in RADII {
                    let key = cell_of(lat, lon, radius);
                    let (c_lat, c_lon) = centre(key, radius);
                    assert_eq!(cell_of(c_lat, c_lon, radius), key, "{lat} {lon} {radius}");
                }
            }
        }
    }

    #[test]
    fn two_places_30_m_apart_share_a_250_m_cell() {
        let key = cell_of(56.9, 9.5, 250.0);
        let (lat, lon) = centre(key, 250.0);
        assert_eq!(cell_of(lat, lon, 250.0), key);
        assert_eq!(cell_of(lat + 30.0 / 110_570.0, lon, 250.0), key);
        assert_eq!(cell_of(lat, lon + 30.0 / 61_441.6, 250.0), key);
    }

    #[test]
    fn places_1_km_apart_do_not() {
        let (lat, lon) = centre(cell_of(56.9, 9.5, 250.0), 250.0);
        assert_ne!(cell_of(lat, lon, 250.0), cell_of(lat + 1000.0 / 110_570.0, lon, 250.0));
        assert_ne!(cell_of(lat, lon, 250.0), cell_of(lat, lon + 1000.0 / 61_441.6, 250.0));
    }

    /// The Kotlin formulas worked through for (56.9000, 9.5000) with a corner radius of 250 m:
    ///
    /// ```text
    /// band = floor(56.9) = 56
    /// x = 9.5 * 111320 * cos(56.5 deg) = 9.5 * 61441.62520493831 = 583695.439446914
    /// y = 56.9 * 110570 = 6291433.0
    /// q = (sqrt(3)/3 * x - y/3) / 250 = -7040.590456975602
    /// r = (2/3 * y) / 250 = 16777.154666666665
    /// s = -q - r = -9736.564209691063
    /// roundToInt: rq = -7041, rr = 16777, rs = -9737
    /// differences: dq = 0.40954, dr = 0.15467, ds = 0.43579; ds is the largest, so q and r stay
    /// centre: x = 250 * sqrt(3) * (q + r/2), y = 250 * 1.5 * r, divided by the scales of band 56:
    /// latitude 56.89947544541919, longitude 9.496568716298677
    /// ```
    #[test]
    fn matches_the_phone() {
        let key = cell_of(56.9, 9.5, 250.0);
        assert_eq!(key, CellKey { band: 56, q: -7041, r: 16777 });
        let (lat, lon) = centre(key, 250.0);
        assert!((lat - 56.899_475_445_419_19).abs() < 1e-9, "{lat}");
        assert!((lon - 9.496_568_716_298_677).abs() < 1e-9, "{lon}");
    }

    #[test]
    fn rounding_is_kotlins_half_up() {
        // Kotlin's roundToInt rounds a tie towards positive infinity; Rust's round() would go away from zero.
        assert_eq!(round_half_up(2.5), 3.0);
        assert_eq!(round_half_up(-2.5), -2.0);
        assert_eq!(round_half_up(-2.51), -3.0);
        assert_eq!(round_half_up(0.499_999_999_999_999_94), 0.0);
    }

    #[test]
    fn a_cell_on_a_band_edge_keeps_the_band_of_the_place() {
        // As on the phone, the band is that of the place, even when the hexagon reaches across the whole degree.
        assert_eq!(cell_of(56.999_999, 9.5, 5000.0).band, 56);
        assert_eq!(cell_of(57.000_001, 9.5, 5000.0).band, 57);
    }
}
