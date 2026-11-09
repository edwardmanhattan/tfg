//! MEASUREMENT: what a chart at the console's own caps costs.
//!
//! `src/ground.rs` refuses a file past 40 MB / 40 megapixels and downscales
//! past 8192 px on a side. Those three numbers were chosen for a decoded
//! footprint under ~128 MB, not measured. This example measures the worst case
//! the caps allow, so the numbers can be a decision instead of a guess:
//!
//!   * how long `import_image` takes to decode, hold and re-encode a chart at
//!     the cap (once, at import), and what that costs in peak memory;
//!   * how long the renderer takes to take that picture up and draw the first
//!     frame with it, and how big the frames are after.
//!
//! Run: `cargo run --release --example ground_caps`
//!
//! Nothing here asserts. It prints, and the decision is made from the numbers
//! in `docs/adr/0029-...` and in the issue that asked for them.

use tfg::ground::{GroundCorner, GroundCorners, GroundStyle};
use tfg::map_geometry::MAP_STYLE;
use tfg::map_render::{prepare_runtime_cache, LiveMap};
use tfg::paths::AppPaths;

/// The cap in `ground::import_image`, and therefore the chart this measures:
/// 8192 on the long edge and just under 40 megapixels.
fn edge() -> u32 {
    std::env::var("CAPS_EDGE").ok().and_then(|v| v.parse().ok()).unwrap_or(4096)
}
fn height() -> u32 {
    std::env::var("CAPS_H").ok().and_then(|v| v.parse().ok()).unwrap_or(2440)
}

/// Peak resident memory of this process, in MB. The kernel's own high-water
/// mark, not a sample: a decode this big peaks inside one call.
fn peak_mb() -> f64 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: f64 = rest
                .trim()
                .trim_end_matches("kB")
                .trim()
                .parse()
                .unwrap_or(0.0);
            return kb / 1024.0;
        }
    }
    0.0
}

fn rss_mb() -> f64 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: f64 = rest
                .trim()
                .trim_end_matches("kB")
                .trim()
                .parse()
                .unwrap_or(0.0);
            return kb / 1024.0;
        }
    }
    0.0
}

/// A chart-shaped picture: a gradient with some structure, so it compresses
/// like a scanned chart rather than like noise (noise would measure the PNG
/// encoder, not the chart).
fn a_chart() -> Vec<u8> {
    let mut buf = Vec::with_capacity((edge() as usize) * (height() as usize) * 4);
    for y in 0..height() {
        for x in 0..edge() {
            let sea = ((x / 64 + y / 64) % 2) as u8;
            let depth = ((x * 255) / edge()) as u8;
            let land = ((y * 255) / height()) as u8;
            buf.extend_from_slice(&[
                depth.saturating_sub(sea * 30),
                land.saturating_sub(sea * 20),
                if sea == 1 { 90 } else { 150 },
                255,
            ]);
        }
    }
    buf
}

fn main() {
    let paths = AppPaths::discover().expect("data dir");
    let dir = std::env::temp_dir().join("tfg-ground-caps");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let source = dir.join("a-big-chart.png");

    println!("picture {} x {} px ({} MP)", edge(), height(), (edge() as u64 * height() as u64) / 1_000_000);
    let started = std::time::Instant::now();
    let img = image::RgbaImage::from_raw(edge(), height(), a_chart()).expect("picture");
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).expect("encode");
    let bytes = png.into_inner();
    drop(img);
    std::fs::write(&source, &bytes).expect("write");
    println!(
        "source PNG: {:.1} MB on disk, made in {:.1}s",
        bytes.len() as f64 / (1024.0 * 1024.0),
        started.elapsed().as_secs_f64()
    );
    drop(bytes);

    // THE IMPORT, as the console does it.
    let started = std::time::Instant::now();
    let record = tfg::ground::import_image(&source, &dir).expect("import");
    println!(
        "import: {:.2}s, peak {} MB, resident {} MB, stored {} x {}",
        started.elapsed().as_secs_f64(),
        peak_mb(),
        rss_mb(),
        record.image_width,
        record.image_height
    );

    // THE CARD'S PREVIEW, at the size the card asks for.
    let image = tfg::ground::GroundRecord::image_in(&dir.join(&record.slug));
    let started = std::time::Instant::now();
    let (pw, ph, px) = tfg::ground::preview_rgba(&image, 900).expect("preview");
    println!(
        "preview {} x {} ({} MB of RGBA) in {:.2}s, peak {} MB",
        pw,
        ph,
        px.len() / (1024 * 1024),
        started.elapsed().as_secs_f64(),
        peak_mb()
    );
    drop(px);

    // THE RENDERER, given that picture: the first frame is where the texture is
    // uploaded, so its time is the upload.
    let corners = GroundCorners::new(
        GroundCorner { lat: 0.0, lon: 100.0 },
        GroundCorner { lat: 0.0, lon: 102.0 },
        GroundCorner { lat: -1.5, lon: 102.0 },
        GroundCorner { lat: -1.5, lon: 100.0 },
    );
    let style = corners.style_json("Caps").replace(
        "\"raster-opacity\":1",
        "\"raster-opacity\":1,\"raster-resampling\":\"linear\"",
    );
    let chart = std::fs::read(&image).expect("read");
    let ground = GroundStyle::Custom { json: style, png: chart };
    let cache = prepare_runtime_cache(&paths.map_cache).expect("map cache");
    let frame_w = 1512u32;
    let frame_h = 814u32;
    let zoom = corners.fit_zoom((f64::from(frame_w), f64::from(frame_h)));
    let centre = corners.pixel_at((0.5, 0.5));
    println!("drawing at zoom {zoom:.3}, centre {centre:?}");

    let started = std::time::Instant::now();
    let mut map = LiveMap::new(
        centre,
        zoom,
        frame_w,
        frame_h,
        MAP_STYLE,
        cache,
        &ground,
    );
    map.set_center(centre, zoom);
    let first = started.elapsed().as_secs_f64();
    let started = std::time::Instant::now();
    map.pump(6);
    let pumped = started.elapsed().as_secs_f64();
    let started = std::time::Instant::now();
    let frame = map.frame_rgba();
    println!(
        "renderer: built in {first:.2}s, 6 pumps in {pumped:.2}s ({:.1} ms/frame), \
         frame {} x {} read in {:.1} ms, resident {} MB, peak {} MB",
        pumped * 1000.0 / 6.0,
        frame_w,
        frame_h,
        started.elapsed().as_secs_f64() * 1000.0,
        rss_mb(),
        peak_mb()
    );
    println!("frame has {} bytes of RGBA", frame.len());

    // Keep the picture for the eye, and clean the rest away.
    image::RgbaImage::from_raw(frame_w, frame_h, frame)
        .expect("frame")
        .save("/tmp/ground_caps.png")
        .ok();
    let _ = std::fs::remove_dir_all(&dir);
    println!("frame written to /tmp/ground_caps.png");
}
