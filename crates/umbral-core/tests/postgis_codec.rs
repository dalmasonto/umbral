//! The sqlx glue behind `umbral::orm::Geometry` (the `postgis` feature), against a real PostGIS.
//!
//! `Geometry` binds as a `geometry` parameter (`Encode`) and decodes a `geometry` cell (`Decode`).
//! The bytes are geozero's, the trait impls around them are umbral's. This pins the behaviour the
//! impls must keep, whichever sqlx release they are written against: the typed value goes out
//! as EWKB PostGIS accepts, and what PostGIS sends back, with or without an SRID, comes in as
//! the same shape.
//!
//! No table: each test binds a `Geometry` into a `SELECT`, so nothing is created or left behind.
//!
//! Self-skips unless `UMBRAL_TEST_POSTGRES_URL` names a server with the `postgis` extension
//! installed, and is `#[ignore]`d so a plain `cargo test` reports it as ignored, not passed:
//!   UMBRAL_TEST_POSTGRES_URL=postgres://… cargo test -p umbral-core --features postgis \
//!     --test postgis_codec -- --ignored

#![cfg(feature = "postgis")]

use geo_types::{Coord, Geometry as GeoGeometry, LineString, Point, Polygon};
use sqlx::PgPool;
use umbral_core::orm::gis::Geometry;

async fn pool() -> Option<PgPool> {
    let Ok(url) = std::env::var("UMBRAL_TEST_POSTGRES_URL") else {
        eprintln!("skipping: UMBRAL_TEST_POSTGRES_URL not set");
        return None;
    };
    Some(PgPool::connect(&url).await.expect("connect Postgres"))
}

fn point(x: f64, y: f64) -> Geometry {
    Geometry(GeoGeometry::Point(Point::new(x, y)))
}

fn ring(pts: &[(f64, f64)]) -> LineString<f64> {
    LineString::from(pts.iter().map(|&(x, y)| Coord { x, y }).collect::<Vec<_>>())
}

#[tokio::test]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL pointing at a Postgres server with PostGIS"]
async fn a_geometry_goes_out_as_a_parameter_and_comes_back_equal() {
    let Some(pool) = pool().await else { return };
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
    ];
    for sent in cases {
        let back: Geometry = sqlx::query_scalar("SELECT $1::geometry")
            .bind(&sent)
            .fetch_one(&pool)
            .await
            .unwrap_or_else(|e| panic!("round trip of {sent:?} failed: {e}"));
        assert_eq!(back, sent);
    }
}

#[tokio::test]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL pointing at a Postgres server with PostGIS"]
async fn the_bytes_a_bound_geometry_becomes_are_the_geometry_postgis_reads() {
    let Some(pool) = pool().await else { return };
    // Asked of PostGIS itself, not of our decoder, so a symmetric encode/decode bug cannot hide.
    let (wkt, srid): (String, i32) =
        sqlx::query_as("SELECT ST_AsText(g), ST_SRID(g) FROM (SELECT $1::geometry AS g) t")
            .bind(point(36.8, -1.3))
            .fetch_one(&pool)
            .await
            .expect("PostGIS reads the bound geometry");
    assert_eq!(wkt, "POINT(36.8 -1.3)");
    assert_eq!(srid, 0, "a geo_types value carries no SRID");
}

#[tokio::test]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL pointing at a Postgres server with PostGIS"]
async fn a_cell_that_carries_an_srid_decodes_to_the_same_shape() {
    let Some(pool) = pool().await else { return };
    let back: Geometry = sqlx::query_scalar("SELECT ST_GeomFromEWKT('SRID=4326;POINT(1 2)')")
        .fetch_one(&pool)
        .await
        .expect("an SRID-bearing point decodes");
    assert_eq!(back, point(1.0, 2.0), "the SRID is read and dropped");
}

#[tokio::test]
#[ignore = "needs UMBRAL_TEST_POSTGRES_URL pointing at a Postgres server with PostGIS"]
async fn a_null_cell_is_none_for_an_option_and_an_error_for_a_bare_geometry() {
    let Some(pool) = pool().await else { return };
    let optional: Option<Geometry> = sqlx::query_scalar("SELECT NULL::geometry")
        .fetch_one(&pool)
        .await
        .expect("Option<Geometry> reads NULL");
    assert_eq!(optional, None);

    let bare = sqlx::query_scalar::<_, Geometry>("SELECT NULL::geometry")
        .fetch_one(&pool)
        .await;
    let err = bare.expect_err("a NULL cell cannot be a bare Geometry");
    assert!(
        err.to_string().contains("NULL"),
        "the error names the NULL cell: {err}"
    );
}
