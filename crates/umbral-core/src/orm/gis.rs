//! PostGIS spatial value type (`postgis` feature).
//!
//! [`Geometry`] is umbral's Rust binding for a PostGIS `geometry` / `geography`
//! column — a thin newtype over `geo_types::Geometry<f64>`, exactly the way
//! [`crate::orm::TsVector`] binds `tsvector`. It carries:
//!
//! - **sqlx `Type`/`Encode`/`Decode` for Postgres**, reading and writing EWKB
//!   (the binary wire form PostGIS speaks): `geozero` parses and writes the bytes,
//!   the sqlx glue around it is this module's own.
//! - **serde as GeoJSON**, so REST payloads and Leaflet/Mapbox clients consume
//!   it directly.
//!
//! The whole module is behind `#[cfg(feature = "postgis")]`: an app that never
//! declares a spatial column compiles none of the geo stack. The lightweight
//! [`crate::orm::SqlType::Geometry`] variant and its DDL/gating live in core
//! unconditionally; only this codec is gated.
//!
//! ## Wire strategy
//!
//! Writes flow through the ORM's JSON coerce path, so a geometry value reaches
//! the binder as a `serde_json::Value` (a GeoJSON object, or an EWKT / EWKB-hex
//! string). [`coerce_to_ewkt`] turns any of those into an EWKT string
//! (`SRID=4326;POINT(…)`) stamped with the column's declared SRID, which binds
//! straight into a `geometry` column via PostGIS's text→geometry cast — no
//! function-wrapping in the query builder. Reads decode EWKB into [`Geometry`]
//! and re-serialize as GeoJSON.

use geo_types::Geometry as GeoGeometry;
use geozero::{ToJson, ToWkt};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A spatial value: a `geo_types::Geometry<f64>` that round-trips through a
/// PostGIS `geometry`/`geography` column (EWKB on the wire) and serializes as
/// GeoJSON.
#[derive(Debug, Clone, PartialEq)]
pub struct Geometry(pub GeoGeometry<f64>);

impl Geometry {
    /// The inner `geo_types` geometry.
    pub fn into_inner(self) -> GeoGeometry<f64> {
        self.0
    }

    /// EWKT with the given SRID, e.g. `SRID=4326;POINT(36.8 -1.3)`. This is the
    /// text form that binds directly into a PostGIS column.
    pub fn to_ewkt(&self, srid: i32) -> Result<String, String> {
        let wkt = self.0.to_wkt().map_err(|e| e.to_string())?;
        Ok(format!("SRID={srid};{wkt}"))
    }

    /// A GeoJSON `serde_json::Value` for this geometry.
    pub fn to_geojson_value(&self) -> Result<serde_json::Value, String> {
        let json = self.0.to_json().map_err(|e| e.to_string())?;
        serde_json::from_str(&json).map_err(|e| e.to_string())
    }

    /// Parse a GeoJSON geometry `serde_json::Value` into a [`Geometry`].
    pub fn from_geojson_value(value: &serde_json::Value) -> Result<Geometry, String> {
        let s = value.to_string();
        Self::from_geojson_str(&s)
    }

    /// Parse a GeoJSON geometry string into a [`Geometry`].
    pub fn from_geojson_str(s: &str) -> Result<Geometry, String> {
        use geozero::ToGeo;
        use geozero::geojson::GeoJson;
        let geom = GeoJson(s).to_geo().map_err(|e| e.to_string())?;
        Ok(Geometry(geom))
    }
}

impl From<GeoGeometry<f64>> for Geometry {
    fn from(g: GeoGeometry<f64>) -> Self {
        Geometry(g)
    }
}

// --- serde: GeoJSON in both directions ------------------------------------

impl Serialize for Geometry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let value = self.to_geojson_value().map_err(serde::ser::Error::custom)?;
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Geometry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Geometry::from_geojson_value(&value).map_err(serde::de::Error::custom)
    }
}

// --- sqlx Postgres: EWKB codec ---------------------------------------------
//
// `geozero` reads and writes the EWKB bytes (`from_ewkb` / `to_ewkb` below); the sqlx
// side is ours. geozero's own `with-postgis-sqlx` feature links one fixed sqlx release
// and so keeps a second copy of `sqlx-core` in the build (and the workspace on that
// release's version), while the two trait impls it provides are a few lines each.

/// EWKB bytes as PostGIS sends them (binary format) to a [`Geometry`]. An SRID in the
/// bytes is read and dropped: `geo_types` has nowhere to keep it.
fn from_ewkb(mut blob: &[u8]) -> Result<Geometry, String> {
    use geozero::wkb::{FromWkb, WkbDialect};
    GeoGeometry::<f64>::from_wkb(&mut blob, WkbDialect::Ewkb)
        .map(Geometry)
        .map_err(|e| e.to_string())
}

/// A [`Geometry`] as little-endian EWKB with no SRID, the form PostGIS accepts for a
/// `geometry` parameter.
fn to_ewkb(geom: &Geometry) -> Result<Vec<u8>, String> {
    use geozero::GeozeroGeometry;
    use geozero::wkb::{WkbDialect, WkbWriter};
    let mut out = Vec::new();
    let mut writer = WkbWriter::with_opts(
        &mut out,
        WkbDialect::Ewkb,
        geom.0.dims(),
        geom.0.srid(),
        Vec::new(),
    );
    geom.0
        .process_geom(&mut writer)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

impl sqlx::Type<sqlx::Postgres> for Geometry {
    fn type_info() -> sqlx::postgres::PgTypeInfo {
        // PostGIS registers `geometry` (and `geography`) as extension types;
        // matching by name lets sqlx bind/decode them without a built-in oid.
        sqlx::postgres::PgTypeInfo::with_name("geometry")
    }

    fn compatible(ty: &sqlx::postgres::PgTypeInfo) -> bool {
        use sqlx::TypeInfo;
        let name = ty.name().to_ascii_lowercase();
        name == "geometry" || name == "geography"
    }
}

impl<'r> sqlx::Decode<'r, sqlx::Postgres> for Geometry {
    fn decode(
        value: sqlx::postgres::PgValueRef<'r>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        use sqlx::ValueRef;
        if value.is_null() {
            return Err("decoded a NULL/empty PostGIS geometry".into());
        }
        let blob = <&[u8] as sqlx::Decode<sqlx::Postgres>>::decode(value)?;
        Ok(from_ewkb(blob)?)
    }
}

impl<'q> sqlx::Encode<'q, sqlx::Postgres> for Geometry {
    fn encode_by_ref(
        &self,
        buf: &mut sqlx::postgres::PgArgumentBuffer,
    ) -> Result<sqlx::encode::IsNull, Box<dyn std::error::Error + Send + Sync>> {
        buf.extend_from_slice(&to_ewkb(self)?);
        Ok(sqlx::encode::IsNull::No)
    }
}

// --- core coerce / decode helpers the SqlType arms call --------------------

/// Turn a geometry write value — a GeoJSON object, an EWKT string, or an
/// EWKB-hex string — into an EWKT string stamped with `srid`, ready to bind as
/// text into a PostGIS column. `srid == 0` leaves the value's own SRID intact
/// (no `SRID=` prefix is forced).
pub fn coerce_to_ewkt(value: &serde_json::Value, srid: i32) -> Result<String, String> {
    match value {
        // Already text: an EWKT (`SRID=…;POINT(…)`) or bare WKT, or EWKB hex.
        // Pass strings straight through — PostGIS's text→geometry cast parses
        // all of these. A bare WKT with no SRID relies on the column typmod.
        serde_json::Value::String(s) => Ok(s.clone()),
        // A GeoJSON geometry object: parse and re-emit as EWKT with the SRID.
        serde_json::Value::Object(_) => {
            let geom = Geometry::from_geojson_value(value)?;
            geom.to_ewkt(srid)
        }
        other => Err(format!(
            "expected a GeoJSON geometry object or a WKT/EWKT string, got {other}"
        )),
    }
}

/// Decode a Postgres geometry cell into a GeoJSON `serde_json::Value` (the
/// dynamic REST/admin read path). Nullable columns hand `Option<Geometry>`.
pub fn geometry_to_geojson(geom: &Geometry) -> Result<serde_json::Value, String> {
    geom.to_geojson_value()
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo_types::{
        Coord, GeometryCollection, Line, LineString, MultiLineString, MultiPoint, MultiPolygon,
        Point, Polygon, Rect, Triangle,
    };

    /// `SELECT 'SRID=4326;POINT(1 2)'::geometry` in binary format, as PostGIS sends it:
    /// little-endian, type 1 with the SRID flag (0x20000000), SRID 4326, then x and y.
    const POSTGIS_POINT_WITH_SRID: [u8; 25] = [
        0x01, 0x01, 0x00, 0x00, 0x20, 0xE6, 0x10, 0x00, 0x00, // order, type|SRID flag, SRID
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF0, 0x3F, // x = 1.0
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, // y = 2.0
    ];

    /// The same point with no SRID: what the encoder writes for a `geo_types` value.
    const POINT_NO_SRID: [u8; 21] = [
        0x01, 0x01, 0x00, 0x00, 0x00, // order, type
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF0, 0x3F, // x = 1.0
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, // y = 2.0
    ];

    fn point(x: f64, y: f64) -> Geometry {
        Geometry(GeoGeometry::Point(Point::new(x, y)))
    }

    fn ring(pts: &[(f64, f64)]) -> LineString<f64> {
        LineString::from(pts.iter().map(|&(x, y)| Coord { x, y }).collect::<Vec<_>>())
    }

    #[test]
    fn decodes_the_bytes_postgis_sends_for_a_point_that_carries_an_srid() {
        let got = from_ewkb(&POSTGIS_POINT_WITH_SRID).expect("a valid EWKB point");
        assert_eq!(got, point(1.0, 2.0));
    }

    #[test]
    fn a_point_is_written_as_little_endian_ewkb_without_an_srid() {
        let bytes = to_ewkb(&point(1.0, 2.0)).expect("encodes");
        assert_eq!(bytes, POINT_NO_SRID);
    }

    #[test]
    fn every_geometry_kind_a_column_holds_round_trips_through_ewkb() {
        let square = ring(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0), (0.0, 0.0)]);
        let hole = ring(&[(1.0, 1.0), (2.0, 1.0), (2.0, 2.0), (1.0, 2.0), (1.0, 1.0)]);
        let cases = [
            point(36.8219, -1.2921),
            Geometry(GeoGeometry::LineString(ring(&[
                (0.0, 0.0),
                (1.5, 2.5),
                (3.0, 1.0),
            ]))),
            Geometry(GeoGeometry::Polygon(Polygon::new(square.clone(), vec![]))),
            Geometry(GeoGeometry::Polygon(Polygon::new(square, vec![hole]))),
            Geometry(GeoGeometry::MultiPoint(
                vec![Point::new(0.0, 0.0), Point::new(-3.5, 9.25)].into(),
            )),
        ];
        for case in cases {
            let bytes = to_ewkb(&case).expect("encodes");
            assert_eq!(from_ewkb(&bytes).expect("decodes"), case);
        }
    }

    #[test]
    fn bytes_that_are_not_ewkb_are_an_error_and_not_a_panic() {
        assert!(from_ewkb(&[]).is_err(), "empty input");
        assert!(from_ewkb(&[0x01, 0x02, 0x03]).is_err(), "truncated header");
        // A valid header promising a point, with the coordinates cut off.
        assert!(from_ewkb(&POINT_NO_SRID[..12]).is_err(), "truncated body");
    }

    /// `Encode` has no failure to report, and this is why: the writer geozero drives for a
    /// `geo_types` value has no error path (it writes into a `Vec`, the SRID is `None`, and it
    /// never asks for the empty-point or curve methods a writer may refuse). If a geozero or
    /// `geo_types` release ever adds one, this is the test that shows which value found it.
    #[test]
    fn every_geo_types_variant_encodes() {
        let c = |x: f64, y: f64| Coord { x, y };
        let poly = Polygon::new(
            ring(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 0.0)]),
            vec![],
        );
        let all = [
            point(1.0, 2.0),
            Geometry(GeoGeometry::Line(Line::new(c(0.0, 0.0), c(1.0, 1.0)))),
            Geometry(GeoGeometry::LineString(ring(&[(0.0, 0.0), (1.0, 1.0)]))),
            Geometry(GeoGeometry::Polygon(poly.clone())),
            Geometry(GeoGeometry::MultiPoint(MultiPoint(vec![Point::new(
                0.0, 0.0,
            )]))),
            Geometry(GeoGeometry::MultiLineString(MultiLineString(vec![ring(
                &[(0.0, 0.0), (1.0, 1.0)],
            )]))),
            Geometry(GeoGeometry::MultiPolygon(MultiPolygon(vec![poly]))),
            Geometry(GeoGeometry::Rect(Rect::new(c(0.0, 0.0), c(2.0, 1.0)))),
            Geometry(GeoGeometry::Triangle(Triangle::new(
                c(0.0, 0.0),
                c(4.0, 0.0),
                c(0.0, 3.0),
            ))),
            Geometry(GeoGeometry::GeometryCollection(GeometryCollection(vec![
                GeoGeometry::Point(Point::new(1.0, 2.0)),
                GeoGeometry::Rect(Rect::new(c(0.0, 0.0), c(2.0, 1.0))),
            ]))),
            // Containers with nothing in them.
            Geometry(GeoGeometry::MultiPoint(MultiPoint(vec![]))),
            Geometry(GeoGeometry::GeometryCollection(GeometryCollection(vec![]))),
            Geometry(GeoGeometry::LineString(LineString(vec![]))),
            // Coordinates that are not finite are numbers to the writer, not errors.
            point(f64::NAN, f64::NAN),
            point(f64::INFINITY, f64::NEG_INFINITY),
        ];
        for geom in &all {
            let bytes = to_ewkb(geom).unwrap_or_else(|e| panic!("{geom:?} did not encode: {e}"));
            assert!(
                bytes.len() >= 5,
                "{geom:?} wrote only {} bytes",
                bytes.len()
            );
        }
    }
}
