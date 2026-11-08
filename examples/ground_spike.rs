//! SPIKE: does a CUSTOM GROUND draw, and does it land where the console's own
//! projection says it does?
//!
//! The whole custom-ground design rests on two bets, and this example settles
//! both before a single line of UI exists:
//!
//! 1. **MapLibre Native can draw an image from memory.** The picture is served
//!    by a `FileSource` registered for the `asset://` scheme
//!    ([`tfg::map_render::ground_assets`]), which is registered before the
//!    renderer is built because MapLibre caches its sources at construction.
//! 2. **The picture's warp agrees with `project_mercator`.** A marker is
//!    placed by the console's own projection, so a chart whose interior drifted
//!    from it would put every hull a few pixels off its own feature. The test
//!    paints a dot at a known image pixel, georeferences the image with four
//!    corners, and asks where the console says that dot's latitude and
//!    longitude are on screen — then looks for the dot in the frame.
//!
//! Run: `cargo run --example ground_spike`
//!
//! A non-zero exit means the design needs re-deciding: either the image source
//! is not served, or its warp disagrees with the client's projection.

use tfg::ground::{GroundCorner, GroundCorners, GroundStyle};
use tfg::map_geometry::{project_mercator, MAP_STYLE};
use tfg::map_render::{prepare_runtime_cache, LiveMap};
use tfg::paths::AppPaths;

const W: u32 = 800;
const H: u32 = 600;
const IMG_W: u32 = 512;
const IMG_H: u32 = 256;
/// The dot's place in the IMAGE, as a fraction of its width and height. Inside
/// the top-left quadrant but NOT at its centre, so the quadrant sample and the
/// dot cannot be confused for one another.
const DOT_UV: (f64, f64) = (0.42, 0.42);
/// The dot's radius in image pixels.
const DOT_R: i64 = 3;

/// Four quadrants of one colour each, and a black dot at `DOT_UV`.
fn a_chart() -> Vec<u8> {
    let mut rgba = vec![0u8; (IMG_W * IMG_H * 4) as usize];
    let dot = (
        (DOT_UV.0 * IMG_W as f64) as i64,
        (DOT_UV.1 * IMG_H as f64) as i64,
    );
    for y in 0..IMG_H as i64 {
        for x in 0..IMG_W as i64 {
            let i = ((y as u32 * IMG_W + x as u32) * 4) as usize;
            let mut rgb = if x < IMG_W as i64 / 2 {
                if y < IMG_H as i64 / 2 {
                    [220, 40, 40] // top left: red
                } else {
                    [40, 80, 220] // bottom left: blue
                }
            } else if y < IMG_H as i64 / 2 {
                [40, 180, 80] // top right: green
            } else {
                [230, 220, 60] // bottom right: yellow
            };
            if (x - dot.0).abs() <= DOT_R && (y - dot.1).abs() <= DOT_R {
                rgb = [0, 0, 0];
            }
            rgba[i] = rgb[0];
            rgba[i + 1] = rgb[1];
            rgba[i + 2] = rgb[2];
            rgba[i + 3] = 255;
        }
    }
    let img = image::RgbaImage::from_raw(IMG_W, IMG_H, rgba).expect("a chart");
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png)
        .expect("png");
    png.into_inner()
}

/// A 2° x 1° patch of sea off Jakarta.
fn corners() -> GroundCorners {
    GroundCorners::new(
        GroundCorner::new(-6.0, 106.0),
        GroundCorner::new(-6.0, 108.0),
        GroundCorner::new(-7.0, 108.0),
        GroundCorner::new(-7.0, 106.0),
    )
}

fn px(frame: &[u8], x: i64, y: i64) -> [u8; 3] {
    let x = x.clamp(0, W as i64 - 1) as usize;
    let y = y.clamp(0, H as i64 - 1) as usize;
    let i = (y * W as usize + x) * 4;
    [frame[i], frame[i + 1], frame[i + 2]]
}

fn main() {
    let paths = AppPaths::discover().expect("data dir");
    let cache = prepare_runtime_cache(&paths.map_cache).expect("map cache");
    let corners = corners();
    let fit = corners.fit_zoom((W as f64, H as f64));
    // The cover zoom plus a little: the picture is then slightly larger than
    // the frame, so its interior is what is measured rather than its corners —
    // and a 2° chart's own width overflows this 4:3 frame, so the dot stays on
    // screen.
    let zoom = fit + 0.1;
    let centre = corners.pixel_at((0.5, 0.5));

    let style = corners.style_json("Ground spike").replace(
        "\"raster-opacity\":1",
        "\"raster-opacity\":1,\"raster-resampling\":\"nearest\"",
    );
    let ground = GroundStyle::Custom {
        json: style,
        png: a_chart(),
    };

    println!("fit zoom {fit:.3}, drawing at {zoom:.3}, centre {centre:?}");
    let mut map = LiveMap::new(
        centre,
        zoom,
        W,
        H,
        MAP_STYLE,
        cache,
        &ground,
    );
    map.set_center(centre, zoom);
    map.pump(6);
    let frame = map.frame_rgba();
    // The picture itself, for the operator's eye when a number looks wrong.
    {
        let img = image::RgbaImage::from_raw(W, H, frame.clone()).expect("frame");
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).ok();
        std::fs::write("/tmp/ground_spike.png", png.into_inner()).ok();
    }

    // WHERE THE CONSOLE SAYS THE DOT IS. Its lat/lon comes from the corners'
    // own pixel map, and its screen place from the console's projection — the
    // two the whole design has to agree on.
    let (dot_lat, dot_lon) = corners.pixel_at(DOT_UV);
    let (want_x, want_y) = project_mercator(
        dot_lat,
        dot_lon,
        centre,
        zoom,
        W as f64,
        H as f64,
    );
    println!("dot at {dot_lat:.5},{dot_lon:.5} -> screen {want_x:.1},{want_y:.1}");

    // Find the DOT near the prediction, as the centre of the dark blob: the
    // dot is a disc, so its darkest pixel is anywhere inside it and only its
    // centroid says where the picture put it.
    let (mut sum_x, mut sum_y, mut n, mut luma) = (0.0, 0.0, 0i64, f64::MAX);
    for y in (want_y as i64 - 30).max(0)..=(want_y as i64 + 30).min(H as i64 - 1) {
        for x in (want_x as i64 - 30).max(0)..=(want_x as i64 + 30).min(W as i64 - 1) {
            let p = px(&frame, x, y);
            let l = 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64;
            if l < 40.0 {
                sum_x += x as f64;
                sum_y += y as f64;
                n += 1;
                luma = luma.min(l);
            }
        }
    }
    if n == 0 {
        eprintln!("FAIL: no dot drawn near where the console projects it");
        std::process::exit(1);
    }
    let (found_x, found_y) = (sum_x / n as f64, sum_y / n as f64);
    let off = ((found_x - want_x).powi(2) + (found_y - want_y).powi(2)).sqrt();
    println!(
        "dot centroid ({found_x:.1},{found_y:.1}) over {n} px, luma {luma:.0}, {off:.2}px from the projection"
    );

    // The four quadrants, sampled where the console places their own centres.
    let mut quadrant_failures = 0;
    for (name, uv, want) in [
        ("top left red", (0.25, 0.25), [220, 40, 40]),
        ("top right green", (0.75, 0.25), [40, 180, 80]),
        ("bottom left blue", (0.25, 0.75), [40, 80, 220]),
        ("bottom right yellow", (0.75, 0.75), [230, 220, 60]),
    ] {
        let (lat, lon) = corners.pixel_at(uv);
        let (x, y) = project_mercator(lat, lon, centre, zoom, W as f64, H as f64);
        let got = px(&frame, x as i64, y as i64);
        let close = (0..3).all(|i| (got[i] as i32 - want[i] as i32).abs() < 24);
        println!(
            "{name} at {x:.0},{y:.0}: frame {got:?} wanted {want:?} {}",
            if close { "ok" } else { "MISMATCH" }
        );
        if !close {
            quadrant_failures += 1;
        }
    }

    // THE LIVE SWAP: the same scene, given the standard chart and then the
    // custom one back. The camera must survive it, and the picture must arrive
    // — this is the path the console's USE verb takes.
    let mut scene = LiveMap::new(
        centre,
        zoom,
        W,
        H,
        MAP_STYLE,
        prepare_runtime_cache(&paths.map_cache).expect("map cache"),
        &GroundStyle::Standard,
    );
    scene.set_center(centre, zoom);
    scene.pump(4);
    let standard = scene.frame_rgba();
    if let Err(why) = scene.set_ground(
        &GroundStyle::Custom {
            json: corners.style_json("Ground spike").replace(
                "\"raster-opacity\":1",
                "\"raster-opacity\":1,\"raster-resampling\":\"nearest\"",
            ),
            png: a_chart(),
        },
    ) {
        eprintln!("FAIL: the live swap refused: {why}");
        std::process::exit(1);
    }
    scene.set_center(centre, zoom);
    scene.pump(3);
    let swapped = scene.frame_rgba();
    let swapped_mid = px(&swapped, W as i64 / 2, H as i64 / 2);
    let was = px(&standard, W as i64 / 2, H as i64 / 2);
    println!("swap: standard centre {was:?} -> ground centre {swapped_mid:?}");
    if was == swapped_mid {
        eprintln!("FAIL: the swap drew nothing new");
        std::process::exit(1);
    }
    if let Err(why) = scene.set_ground(&GroundStyle::Standard) {
        eprintln!("FAIL: giving the standard chart back refused: {why}");
        std::process::exit(1);
    }
    println!("swap: given back");

    // A picture that never arrived is the failure this spike exists to catch.
    let centre_px = px(&frame, W as i64 / 2, H as i64 / 2);
    println!("frame centre colour {centre_px:?}");

    if luma > 60.0 {
        eprintln!(
            "FAIL: no dark dot near the projection (luma {luma:.0}); the image source is not drawn \
             where the corners place it"
        );
        std::process::exit(1);
    }
    if off > 2.5 {
        eprintln!("FAIL: the picture's warp drifts {off:.2}px from the projection");
        std::process::exit(1);
    }
    if quadrant_failures > 0 {
        eprintln!("FAIL: {quadrant_failures} quadrant(s) drawn in the wrong place or colour");
        std::process::exit(1);
    }
    println!("PASS: the custom ground draws from memory, and it lands where the console projects it");
    // MapLibre's own run loop asserts on teardown in a bare process; the
    // measurement is done, so the process leaves without unwinding it.
    std::process::exit(0);
}
