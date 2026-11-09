//! A CUSTOM GROUND: an image the operator brought, and the four corners that
//! place it on the earth.
//!
//! **Nothing here talks to Minos, and nothing here is sent to it.** A hull's
//! position travels as a latitude and a longitude, an order as a heading and a
//! speed, and the server advances a leg with a rhumb-line formula in metres
//! (`docs/movement-formula.md` in the Minos source). The georeference is a
//! property of THIS console's display: it decides where on the picture a fix
//! falls, what lat/lon a click produces, and how many metres a pixel of the
//! chart is worth — and it changes no simulated position by a millimetre.
//!
//! **Distances are computed in lat/lon and never from pixels.**
//! [`crate::geo::GeoPosition::distance_m`] is the only distance in the client's
//! map arithmetic; the corners are what make the DRAWING agree with it. That is
//! why they have to be right: a wrong corner set puts a hull on the wrong
//! feature of the chart and makes a click place it somewhere the server will
//! then move from.
//!
//! **The projection is the console's own.** A corner is a latitude and a
//! longitude; it becomes a place on the picture through
//! [`crate::map_geometry::world_px`] like every other coordinate, so the chart
//! and the markers cannot be two projections of one earth. The image is served
//! to MapLibre as an `image` source whose `coordinates` are these four corners,
//! and the camera stays Web Mercator — which is what keeps the gestures, the
//! hit tests, the true-scale hull footprints and the control plane's camera
//! untouched.
//!
//! **The parallelogram rule, and why it matters.** An image source draws its
//! quad as a textured mesh (two triangles), so the mapping is EXACT when the
//! four corners form a parallelogram in Mercator x/y — which any axis-aligned
//! or rotated rectangle is — and only approximate when the chart is keystoned
//! (photographed at an angle, or georeferenced from a non-Mercator source).
//! [`GroundCorners::check`] measures that and says so, with the error at the
//! quad's centre in metres, rather than pretending the picture is exact.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The URL the custom ground's image is served at, to MapLibre.
///
/// One fixed name, because the renderer's file source is process-global and
/// registered once: it answers whatever the CURRENT ground's bytes are. The
/// bytes are swapped before the new style is loaded, so a style can never be
/// asking for a picture that is not there.
pub const GROUND_IMAGE_URL: &str = "asset://ground.png";

/// The file a ground's picture is stored as, inside its own directory.
pub const GROUND_IMAGE_FILE: &str = "image.png";
/// The record beside it.
pub const GROUND_RECORD_FILE: &str = "ground.json";

/// One corner of a custom ground, in the earth's own coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundCorner {
    pub lat: f64,
    pub lon: f64,
}

impl GroundCorner {
    pub fn new(lat: f64, lon: f64) -> Self {
        Self { lat, lon }
    }

    /// This corner as a place on the world, at zoom 0 — the console's own
    /// projection, so the chart cannot be a second one.
    pub fn world(&self) -> (f64, f64) {
        crate::map_geometry::world_px(self.lat, self.lon, 0.0)
    }

    pub fn as_position(&self) -> crate::geo::GeoPosition {
        crate::geo::GeoPosition {
            latitude: self.lat,
            longitude: self.lon,
        }
    }
}

/// The four corners that place a custom ground's image.
///
/// **In IMAGE order: top-left, top-right, bottom-right, bottom-left.** The
/// same order MapLibre's `image` source takes, and the order the form asks for
/// them in — one order everywhere, so a corner cannot be named one thing on
/// screen and another on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundCorners {
    pub top_left: GroundCorner,
    pub top_right: GroundCorner,
    pub bottom_right: GroundCorner,
    pub bottom_left: GroundCorner,
}

/// What the corners say about the picture they place.
#[derive(Clone, Debug, PartialEq)]
pub enum GroundCheck {
    /// The quad is a parallelogram in Mercator x/y: the image is placed
    /// exactly, and a marker at a lat/lon lands on the picture's own pixel.
    Exact,
    /// The quad is not a parallelogram: the mesh approximates it, and
    /// `error_m` says by how much at the centre. The operator may still use
    /// the chart — it is theirs — but the console states the cost.
    Approximate { error_m: f64 },
    /// The corners cannot place anything, and why. A refusal is a sentence
    /// because the operator has to be able to fix it.
    Refused(String),
}

/// The slack the parallelogram test allows, as a fraction of the quad's
/// diagonal. Five parts in a thousand is under a pixel on a 2000-px chart and
/// well under the error of reading a corner off a printed graticule by hand.
const PARALLELOGRAM_SLACK: f64 = 0.005;

impl GroundCorners {
    pub fn new(
        top_left: GroundCorner,
        top_right: GroundCorner,
        bottom_right: GroundCorner,
        bottom_left: GroundCorner,
    ) -> Self {
        Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        }
    }

    /// The four corners in IMAGE order — the order everything else uses.
    pub fn all(&self) -> [GroundCorner; 4] {
        [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ]
    }

    /// The corners as world positions at zoom 0, in image order.
    fn quad(&self) -> [(f64, f64); 4] {
        let a = self.all();
        [a[0].world(), a[1].world(), a[2].world(), a[3].world()]
    }

    /// The Mercator bounding box at zoom 0: `(min_x, min_y, max_x, max_y)`.
    pub fn bbox(&self) -> (f64, f64, f64, f64) {
        let q = self.quad();
        let xs = [q[0].0, q[1].0, q[2].0, q[3].0];
        let ys = [q[0].1, q[1].1, q[2].1, q[3].1];
        (
            xs.into_iter().fold(f64::INFINITY, f64::min),
            ys.into_iter().fold(f64::INFINITY, f64::min),
            xs.into_iter().fold(f64::NEG_INFINITY, f64::max),
            ys.into_iter().fold(f64::NEG_INFINITY, f64::max),
        )
    }

    /// The chart's own size on the ground: the top edge west-to-east, and the
    /// left edge north-to-south, in metres.
    ///
    /// Great-circle lengths, because that is the only distance this client
    /// has any business quoting (`docs/movement-formula.md`'s arithmetic stays
    /// the server's). It is what the corner form prints so the operator can
    /// check their reading against the chart's own graticule.
    pub fn extent_m(&self) -> (f64, f64) {
        (
            self.top_left.as_position().distance_m(&self.top_right.as_position()),
            self.top_left
                .as_position()
                .distance_m(&self.bottom_left.as_position()),
        )
    }

    /// Metres per pixel of the IMAGE, per axis, from the corners and the
    /// picture's own pixel size. The honest "how good is this scan" figure.
    pub fn image_mpp(&self, image: (u32, u32)) -> (f64, f64) {
        let (w, h) = (image.0.max(1) as f64, image.1.max(1) as f64);
        let (ew, eh) = self.extent_m();
        (ew / w, eh / h)
    }

    /// Whether the corners place the picture exactly, approximately, or not at
    /// all.
    ///
    /// The order of the tests is the order an operator fixes them in: a value
    /// out of range, then a rectangle that is inside out, then one that is not
    /// a rectangle at all.
    pub fn check(&self) -> GroundCheck {
        for (i, c) in self.all().iter().enumerate() {
            let name = ["top left", "top right", "bottom right", "bottom left"][i];
            if !c.lat.is_finite() || !c.lon.is_finite() {
                return GroundCheck::Refused(format!("the {name} corner is not a number"));
            }
            if !(-90.0..=90.0).contains(&c.lat) {
                return GroundCheck::Refused(format!(
                    "the {name} corner's latitude is {:.4}; a latitude runs from -90 to 90",
                    c.lat
                ));
            }
            if !(-180.0..=180.0).contains(&c.lon) {
                return GroundCheck::Refused(format!(
                    "the {name} corner's longitude is {:.4}; a longitude runs from -180 to 180",
                    c.lon
                ));
            }
        }
        // A CHART THAT CROSSES THE ANTIMERIDIAN. The image source would smear
        // the picture the whole way round the world, so it is refused with a
        // sentence rather than drawn as a band of nonsense.
        let lons = self.all().map(|c| c.lon);
        for pair in [(0, 1), (1, 2), (2, 3), (3, 0)] {
            if (lons[pair.0] - lons[pair.1]).abs() > 180.0 {
                return GroundCheck::Refused(
                    "these corners cross the antimeridian; a chart may not span the date line"
                        .to_string(),
                );
            }
        }
        let q = self.quad();
        // THE WINDING IS THE WHOLE QUESTION, so it is asked before the area.
        // The quad is two triangles sharing the diagonal TL-BR; they must turn
        // the same way round or the four points cross. Asked the other way
        // (the shoelace area first) a bowtie's two lobes cancel and the
        // refusal names the wrong fault.
        //
        // The tolerance is relative to the quad's own span, so a chart is
        // judged against the chart and a sliver of one is caught at any scale.
        let (bx0, by0, bx1, by1) = self.bbox();
        let span = (bx1 - bx0).max(by1 - by0).max(1e-12);
        let degenerate = span * span * 1e-9;
        let a1 = triangle_area(q[0], q[1], q[2]);
        let a2 = triangle_area(q[0], q[2], q[3]);
        if a1.abs() < degenerate || a2.abs() < degenerate {
            return GroundCheck::Refused(
                "these corners enclose no ground \u{2014} they lie on one line".to_string(),
            );
        }
        if a1.signum() != a2.signum() {
            return GroundCheck::Refused(
                "these corners cross over each other \u{2014} walk the image's edge in order"
                    .to_string(),
            );
        }
        // THE PARALLELOGRAM TEST. In a parallelogram the diagonals share a
        // midpoint; the distance between the two midpoints is the keystone,
        // and at the quad's centre it is worth that many world pixels of
        // error. The quad's own diagonal sets the slack, so a huge chart and a
        // small one are judged by the same fraction.
        let mid_ac = midpoint(q[0], q[2]);
        let mid_bd = midpoint(q[1], q[3]);
        let skew = distance(mid_ac, mid_bd);
        let diagonal = distance(q[0], q[2]).max(distance(q[1], q[3]));
        if skew <= diagonal * PARALLELOGRAM_SLACK {
            return GroundCheck::Exact;
        }
        let centre = self.centre_lat();
        let metres = skew * crate::map_geometry::meters_per_pixel(centre, 0.0);
        GroundCheck::Approximate { error_m: metres }
    }

    /// The latitude the corners' centre sits at — the stretch Mercator applies
    /// to a pixel there.
    fn centre_lat(&self) -> f64 {
        self.all().iter().map(|c| c.lat).sum::<f64>() / 4.0
    }

    /// The zoom at which the chart's bounding box COVERS a viewport.
    ///
    /// Cover, not contain, for the reason the frame's own placement gives: a
    /// letterboxed chart would show the console's night behind it. The
    /// operator may still zoom in past this; this is the floor, so the picture
    /// can never be lost in an empty world.
    pub fn fit_zoom(&self, viewport: (f64, f64)) -> f64 {
        let (x0, y0, x1, y1) = self.bbox();
        let (w, h) = (x1 - x0, y1 - y0);
        if w <= 0.0 || h <= 0.0 || viewport.0 <= 0.0 || viewport.1 <= 0.0 {
            return crate::view::ZOOM_MIN;
        }
        (viewport.0 / w).max(viewport.1 / h).log2()
    }

    /// The camera's centre, kept on the chart.
    ///
    /// The bbox and not the bbox expanded by half a viewport: the operator may
    /// pan to the chart's edge, but never off it. A picture nobody can lose is
    /// the whole point of a ground that is not the world.
    pub fn clamp_center(&self, center: (f64, f64)) -> (f64, f64) {
        let (x0, y0, x1, y1) = self.bbox();
        let (x, y) = crate::map_geometry::world_px(center.0, center.1, 0.0);
        if !x.is_finite() || !y.is_finite() {
            return center;
        }
        crate::map_geometry::world_latlon(x.clamp(x0, x1), y.clamp(y0, y1), 0.0)
    }

    /// The image pixel a ground point falls on, for a picture `image` pixels
    /// wide and tall. `None` when the corners are degenerate.
    ///
    /// The inverse of [`Self::pixel_at`]: an affine map from the image's own
    /// unit square onto the Mercator quad, which is exact for the parallelogram
    /// the check demands.
    pub fn image_pixel(&self, image: (u32, u32), at: (f64, f64)) -> Option<(f64, f64)> {
        let q = self.quad();
        let (x, y) = crate::map_geometry::world_px(at.0, at.1, 0.0);
        let e1 = (q[1].0 - q[0].0, q[1].1 - q[0].1); // across: TL -> TR
        let e2 = (q[3].0 - q[0].0, q[3].1 - q[0].1); // down: TL -> BL
        let det = e1.0 * e2.1 - e1.1 * e2.0;
        if det.abs() < 1e-15 {
            return None;
        }
        let d = (x - q[0].0, y - q[0].1);
        let u = (d.0 * e2.1 - d.1 * e2.0) / det;
        let v = (e1.0 * d.1 - e1.1 * d.0) / det;
        Some((u * image.0.max(1) as f64, v * image.1.max(1) as f64))
    }

    /// The ground point an image's unit-square position names — the inverse of
    /// [`Self::image_pixel`], and the fixture's own check that the picture
    /// MapLibre draws agrees with the console's projection.
    pub fn pixel_at(&self, at: (f64, f64)) -> (f64, f64) {
        let q = self.quad();
        let x = q[0].0 + at.0 * (q[1].0 - q[0].0) + at.1 * (q[3].0 - q[0].0);
        let y = q[0].1 + at.0 * (q[1].1 - q[0].1) + at.1 * (q[3].1 - q[0].1);
        crate::map_geometry::world_latlon(x, y, 0.0)
    }

    /// The style that draws this chart and nothing else.
    ///
    /// A `background` layer in the console's night, under one `raster` layer
    /// over an `image` source: the picture is the whole world as far as this
    /// style is concerned, and the camera stays Mercator. `raster-fade-duration`
    /// is zero so a swap is instant rather than a cross-fade nobody asked for.
    pub fn style_json(&self, name: &str) -> String {
        let a = self.all();
        let coordinates: Vec<[f64; 2]> = a.iter().map(|c| [c.lon, c.lat]).collect();
        serde_json::json!({
            "version": 8,
            "name": name,
            "sources": {
                "ground": {
                    "type": "image",
                    "url": GROUND_IMAGE_URL,
                    "coordinates": coordinates,
                }
            },
            "layers": [
                {
                    "id": "ground-background",
                    "type": "background",
                    "paint": { "background-color": "#020617" },
                },
                {
                    "id": "ground-image",
                    "type": "raster",
                    "source": "ground",
                    "paint": { "raster-fade-duration": 0, "raster-opacity": 1 },
                }
            ],
        })
        .to_string()
    }
}

/// A chart being ALIGNED ON THE MAP, before its corners are written.
///
/// **The lightbox method, as arithmetic.** An image can be placed on the earth
/// by a point and a scale when it is north-up and unstretched — which is what
/// a scanned chart is — and then the four corners are just the image's own
/// rectangle projected through that placement. So the operator drags the chart
/// onto the map and sizes it until its geography lines up with the map's, and
/// the georeference falls out of the placement rather than being typed.
///
/// The placement is held in WORLD pixels at zoom 0, not in screen pixels: the
/// chart stays glued to the ground while the operator zooms and pans the map
/// underneath it, which is the whole point of tracing (you align a coastline
/// at one zoom and check it at another).
#[derive(Clone, Debug, PartialEq)]
pub struct GroundTrace {
    /// The image's top-left corner, in world pixels at zoom 0.
    pub origin: (f64, f64),
    /// World pixels per image pixel, per axis.
    ///
    /// **TWO NUMBERS, because the renderer stretches.** An image source maps
    /// the picture onto the quad its corners describe, so the x and y scales of
    /// a recorded chart are already independent — a scan with a distorted
    /// aspect is a real chart. A trace with one scale could not reproduce the
    /// corners of the other kind, so it carries the pair and the drag/size
    /// gestures move them together.
    pub scale: (f64, f64),
    /// The picture's own pixel size.
    pub image: (u32, u32),
}

impl GroundTrace {
    /// The trace a chart's own corners describe, when they are a north-up
    /// rectangle.
    ///
    /// `None` for a turned or keystoned set: those have no single origin and
    /// scale, and starting a trace from one would silently straighten a chart
    /// the operator had placed carefully.
    pub fn from_corners(corners: &GroundCorners, image: (u32, u32)) -> Option<Self> {
        let tl = crate::map_geometry::world_px(corners.top_left.lat, corners.top_left.lon, 0.0);
        let tr = crate::map_geometry::world_px(corners.top_right.lat, corners.top_right.lon, 0.0);
        let bl = crate::map_geometry::world_px(
            corners.bottom_left.lat,
            corners.bottom_left.lon,
            0.0,
        );
        // North-up within a millionth of a world pixel: the top edge level, the
        // left edge plumb.
        if (tl.1 - tr.1).abs() > 1e-9 || (tl.0 - bl.0).abs() > 1e-9 {
            return None;
        }
        let scale = (
            (tr.0 - tl.0) / image.0.max(1) as f64,
            (bl.1 - tl.1) / image.1.max(1) as f64,
        );
        if !scale.0.is_finite() || !scale.1.is_finite() || scale.0 <= 0.0 || scale.1 <= 0.0 {
            return None;
        }
        Some(Self {
            origin: tl,
            scale,
            image,
        })
    }

    /// A trace about half the viewport wide, centred where the map is.
    ///
    /// The starting guess for a chart nobody has placed yet: big enough to
    /// see, small enough to move.
    pub fn centred(image: (u32, u32), centre: (f64, f64), zoom: f64, viewport: (f64, f64)) -> Self {
        let per_image_px =
            (viewport.0.max(64.0) * 0.5) / (2f64.powf(zoom) * image.0.max(1) as f64);
        let (cx, cy) = crate::map_geometry::world_px(centre.0, centre.1, 0.0);
        let (w, h) = (
            image.0.max(1) as f64 * per_image_px,
            image.1.max(1) as f64 * per_image_px,
        );
        Self {
            origin: (cx - w / 2.0, cy - h / 2.0),
            scale: (per_image_px, per_image_px),
            image,
        }
    }

    /// The image's size on the world, in world pixels at zoom 0.
    pub fn world_size(&self) -> (f64, f64) {
        (
            self.image.0.max(1) as f64 * self.scale.0,
            self.image.1.max(1) as f64 * self.scale.1,
        )
    }

    /// The image's two opposite corners in world pixels at zoom 0.
    pub fn world_rect(&self) -> ((f64, f64), (f64, f64)) {
        let (w, h) = self.world_size();
        (self.origin, (self.origin.0 + w, self.origin.1 + h))
    }

    /// The corners this placement implies, in image order.
    pub fn corners(&self) -> GroundCorners {
        let (w, h) = self.world_size();
        let (x, y) = self.origin;
        let at = |dx: f64, dy: f64| {
            let (lat, lon) = crate::map_geometry::world_latlon(x + dx, y + dy, 0.0);
            GroundCorner::new(lat, lon)
        };
        GroundCorners::new(at(0.0, 0.0), at(w, 0.0), at(w, h), at(0.0, h))
    }

    /// The chart, moved by a delta in world pixels.
    pub fn moved(&self, dx: f64, dy: f64) -> Self {
        Self {
            origin: (self.origin.0 + dx, self.origin.1 + dy),
            ..self.clone()
        }
    }

    /// The chart, sized by `factor` about its own centre.
    pub fn scaled(&self, factor: f64) -> Self {
        let factor = factor.clamp(0.05, 20.0);
        let (w, h) = self.world_size();
        let centre = (self.origin.0 + w / 2.0, self.origin.1 + h / 2.0);
        let scale = (self.scale.0 * factor, self.scale.1 * factor);
        let (nw, nh) = (
            self.image.0.max(1) as f64 * scale.0,
            self.image.1.max(1) as f64 * scale.1,
        );
        Self {
            origin: (centre.0 - nw / 2.0, centre.1 - nh / 2.0),
            scale,
            image: self.image,
        }
    }
}

/// One saved custom ground, as this machine keeps it.
///
/// The record and the picture live in one directory (`grounds/<slug>/`), so a
/// ground can be copied to another console by copying one folder. `corners` is
/// `None` for an image that has been imported and not yet calibrated — a real
/// state, and the reason `USE` is not offered for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GroundRecord {
    /// The directory name, and the record's identity. Derived from the source
    /// file's name when it is imported.
    pub slug: String,
    /// What the operator calls it. The slug is a path; this is a name.
    pub name: String,
    pub corners: Option<GroundCorners>,
    pub image_width: u32,
    pub image_height: u32,
    /// The file the image came from, for the operator's own memory.
    pub source_name: String,
    /// When it was imported, RFC3339, for the list's own ordering.
    pub imported_at: String,
}

impl GroundRecord {
    /// The picture's path inside the STORE — `dir` is the grounds root.
    pub fn image_path(&self, dir: &Path) -> PathBuf {
        dir.join(&self.slug).join(GROUND_IMAGE_FILE)
    }

    /// The picture inside a ground's OWN directory — the form the seed and the
    /// map thread use, so one ground is one folder wherever it came from.
    pub fn image_in(dir: &Path) -> PathBuf {
        dir.join(GROUND_IMAGE_FILE)
    }

    /// Read the record that lives in a ground's OWN directory.
    ///
    /// The seed's reader (`TFG_GROUND`), and the reason it is separate from
    /// [`Self::load`]: the store keys a ground by the name of its directory,
    /// while a folder handed to the console already knows what it is.
    pub fn load_dir(dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(dir.join(GROUND_RECORD_FILE)).ok()?;
        let mut record: Self = serde_json::from_str(&text).ok()?;
        if record.slug.is_empty() {
            record.slug = dir
                .file_name()
                .and_then(|n| n.to_str())
                .map(slugify)
                .unwrap_or_else(|| "ground".to_string());
        }
        if record.name.is_empty() {
            record.name = record.slug.clone();
        }
        Some(record)
    }

    /// The record's path inside the ground's directory.
    pub fn record_path(&self, dir: &Path) -> PathBuf {
        dir.join(&self.slug).join(GROUND_RECORD_FILE)
    }

    /// The style this ground draws, when it has been calibrated.
    pub fn style(&self) -> Option<String> {
        self.corners
            .as_ref()
            .map(|corners| corners.style_json(&self.name))
    }

    /// Read one record, or `None` when the directory holds none this build can
    /// read. A corrupt or half-written record is SKIPPED by [`Self::list`],
    /// never fatal: a settings-like file must not be able to stop the console.
    pub fn load(dir: &Path, slug: &str) -> Option<Self> {
        let text = std::fs::read_to_string(dir.join(slug).join(GROUND_RECORD_FILE)).ok()?;
        let mut record: Self = serde_json::from_str(&text).ok()?;
        if record.slug.is_empty() {
            record.slug = slug.to_string();
        }
        Some(record)
    }

    /// Every readable ground, by name. Sorted so the list does not move
    /// between two openings of the panel.
    pub fn list(dir: &Path) -> Vec<Self> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out: Vec<Self> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().to_str().map(|s| s.to_string()))
            .filter_map(|slug| Self::load(dir, &slug))
            .collect();
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        out
    }

    /// Write the record, atomically: a reader either sees the old file or the
    /// new one, never half of either.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let path = self.record_path(dir);
        let parent = path.parent().ok_or_else(|| "no ground directory".to_string())?;
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not make {}: {e}", parent.display()))?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let mut temp = path.clone();
        temp.set_extension("json.part");
        std::fs::write(&temp, text).map_err(|e| format!("could not write {}: {e}", temp.display()))?;
        std::fs::rename(&temp, &path)
            .map_err(|e| format!("could not place {}: {e}", path.display()))?;
        Ok(())
    }

    /// Remove the ground's whole directory — record and picture with it.
    pub fn remove(dir: &Path, slug: &str) -> Result<(), String> {
        let path = dir.join(slug);
        std::fs::remove_dir_all(&path)
            .map_err(|e| format!("could not remove {}: {e}", path.display()))
    }
}

/// Turn a picture file into a ground: decode it with its own orientation,
/// hold it to the console's caps, re-encode PNG, and write it into a folder of
/// its own with an UNCALIBRATED record.
///
/// The caps are the operator's protection and the renderer's: a 12000-px scan
/// is downscaled rather than refused, a file past 24 MB or 16 MP is refused
/// with a sentence, and a file that is not an image answers the same way.
/// Nothing is written until the picture has decoded — a half-imported ground
/// in the list would be a chart that cannot be drawn.
///
/// THE NUMBERS ARE MEASURED NOW, not guessed. `examples/ground_caps.rs` imports
/// a chart at the cap and drives the renderer with it; on this machine
/// (RTX 2050, debug build) an 8192 x 4880 chart — the old cap — cost a 160 MB
/// texture upload, **1109 MB peak RSS**, 578 MB steady, and 86–95 ms a frame
/// while it was drawn. The console is one of several programs on a watch
/// officer's machine, and it is not the one that should be holding a gigabyte.
///
/// The tile pipeline is the honest yardstick: a screenful at the working zoom
/// is about 3000 x 2000 px of raster, so a chart at 4096 on its long edge has
/// more detail than the console can put on a screen — a 2° chart at 4096 px is
/// 54 m/px at the equator against the tiles' 76 m/px at z11 — while a 16 MP
/// import peaks around 150 MB and a 40 MB texture.
pub fn import_image(path: &Path, grounds_dir: &Path) -> Result<GroundRecord, String> {
    const MAX_BYTES: u64 = 24 * 1024 * 1024;
    const MAX_EDGE: u32 = 4096;
    const MAX_PIXELS: u64 = 16_000_000;
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    if meta.len() > MAX_BYTES {
        return Err(format!(
            "that file is {} MB; the console takes 24 MB",
            meta.len() / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let mut img = crate::picture::decode(&bytes).ok_or_else(|| {
        format!(
            "{} is not an image this console can read",
            path.display()
        )
    })?;
    let (w0, h0) = (img.width(), img.height());
    if u64::from(w0) * u64::from(h0) > MAX_PIXELS {
        return Err(format!(
            "that image is {w0} x {h0}; the console takes 16 megapixels"
        ));
    }
    if w0 > MAX_EDGE || h0 > MAX_EDGE {
        img = img.resize(MAX_EDGE, MAX_EDGE, image::imageops::FilterType::Lanczos3);
    }
    let (w, h) = (img.width(), img.height());
    let source_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("a chart")
        .to_string();
    let stem = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("ground")
        .to_string();
    let slug = unique_slug(grounds_dir, &stem);
    let dir = grounds_dir.join(&slug);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| format!("could not encode {} as PNG: {e}", path.display()))?;
    let image_path = GroundRecord::image_in(&dir);
    std::fs::write(&image_path, png.into_inner())
        .map_err(|e| format!("could not write {}: {e}", image_path.display()))?;
    let record = GroundRecord {
        slug,
        name: stem,
        corners: None,
        image_width: w,
        image_height: h,
        source_name,
        imported_at: chrono::Local::now().to_rfc3339(),
    };
    record.save(grounds_dir)?;
    Ok(record)
}

/// A chart's picture, scaled down to something a card can draw.
///
/// Decoded with the console's one decoder (orientation and all), then resized
/// to `max_edge` on its long edge. A 40-megapixel scan is reduced here rather
/// than in the UI thread's paint, and the scale factor is deliberately generous
/// — the card shows the whole chart, and the operator's eye does the rest.
pub fn preview_rgba(path: &Path, max_edge: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let img = crate::picture::decode(&bytes)
        .ok_or_else(|| format!("{} is not an image this console can read", path.display()))?;
    let max_edge = max_edge.max(64);
    let img = if img.width() > max_edge || img.height() > max_edge {
        img.resize(max_edge, max_edge, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let (w, h) = (img.width(), img.height());
    Ok((w, h, img.to_rgba8().into_raw()))
}

/// A folder name no ground already holds.
fn unique_slug(dir: &Path, base: &str) -> String {
    let base = slugify(base);
    if !dir.join(&base).exists() {
        return base;
    }
    for n in 2..1000 {
        let candidate = format!("{base}-{n}");
        if !dir.join(&candidate).exists() {
            return candidate;
        }
    }
    format!("{base}-{}", std::process::id())
}

/// A ground directory's name, made from a file's own: lowercase, alphanumerics
/// and dashes, no path separators, never empty.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "ground".to_string()
    } else {
        out
    }
}

/// What the map draws UNDER the fixes, handed to the map thread.
///
/// The style JSON is built by [`GroundCorners::style_json`] where the corners
/// are known, and the picture travels with it: the renderer's file source is
/// process-global and registered once, so a swap replaces the BYTES and then
/// loads the style — never the other way round.
#[derive(Clone, Debug, Default)]
pub enum GroundStyle {
    /// The standard chart: the tile style the console has always used.
    #[default]
    Standard,
    /// A custom ground: the style built from its corners, and the picture its
    /// `image` source serves.
    Custom { json: String, png: Vec<u8> },
}

/// What the ground panel last asked for, carried back with the answer so a
/// record cannot be filed under the wrong operation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GroundOp {
    Imported,
    Saved,
    Deleted,
}

/// One answer the ground panel waits for.
#[derive(Clone, Debug)]
pub enum GroundEvent {
    /// THE DESKTOP'S FILE CHOOSER CLOSED: the path it picked, or `None` when
    /// the operator cancelled. A cancel is not a failure — it is a decision —
    /// so it clears the card's line instead of reddening it.
    Picked { path: Option<String> },
    /// THE PICTURE, small enough for the card to draw.
    ///
    /// Georeferencing a chart is reading four corners OFF it, so the card has
    /// to show the chart: a form of eight numbers over a picture the operator
    /// cannot see is a form that guesses. The bytes are RGBA, already scaled to
    /// a card's width, and they name the ground they belong to so an answer
    /// that overtakes a pick is dropped rather than painted as another chart.
    Picture {
        slug: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    /// A file operation answered, with the record it was about (absent for a
    /// delete, which has nothing left to name).
    Record {
        op: GroundOp,
        record: Option<GroundRecord>,
    },
    /// THE MAP THREAD COULD NOT DRAW THE CHART. A sentence, because the
    /// operator's next action is to fix the corners or pick another ground —
    /// and because a swap that failed silently would leave the old picture on
    /// screen while the panel claimed the new one.
    Refused(String),
}

// ---------------------------------------------------------------------------
// The arithmetic the checks stand on
// ---------------------------------------------------------------------------

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn midpoint(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// Twice the signed area of a triangle: positive one way round, negative the
/// other. The sign is the whole question ("do these corners cross?"), so the
/// factor of two is left where it is.
fn triangle_area(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Mercator rectangle: two degrees wide, one tall, near Jakarta.
    fn a_rectangle() -> GroundCorners {
        GroundCorners::new(
            GroundCorner::new(-6.0, 106.0),
            GroundCorner::new(-6.0, 108.0),
            GroundCorner::new(-7.0, 108.0),
            GroundCorner::new(-7.0, 106.0),
        )
    }

    /// A rectangle the same, but turned on the earth — still a parallelogram in
    /// Mercator, which is what the check is about. Built by moving the corners
    /// around their own centre.
    fn a_turned_rectangle() -> GroundCorners {
        let (cx, cy) = (107.0, -6.5);
        let turn = |dx: f64, dy: f64| {
            // A small rotation in degrees, then the stretch Mercator puts on a
            // latitude is accounted for by the check itself.
            let (s, c) = (0.34f64.sin(), 0.34f64.cos());
            GroundCorner::new(cy + dx * s + dy * c, cx + dx * c - dy * s)
        };
        GroundCorners::new(turn(-0.5, -1.0), turn(0.5, -1.0), turn(0.5, 1.0), turn(-0.5, 1.0))
    }

    #[test]
    fn a_mercator_rectangle_is_exact() {
        assert_eq!(a_rectangle().check(), GroundCheck::Exact);
        assert_eq!(a_turned_rectangle().check(), GroundCheck::Exact);
    }

    /// The chart's own size is a great-circle measurement of its edges, and
    /// the image's resolution follows from it. Two degrees of longitude at
    /// 6.5° south is about 220 km; one degree of latitude is 111 km almost
    /// anywhere.
    #[test]
    fn the_extent_is_measured_on_the_earth() {
        let (east_west, north_south) = a_rectangle().extent_m();
        assert!(
            (east_west - 220_000.0).abs() < 4_000.0,
            "two degrees of longitude at this latitude: {east_west}"
        );
        assert!(
            (north_south - 111_195.0).abs() < 1_500.0,
            "one degree of latitude: {north_south}"
        );
        // A 1000 x 500 picture of that ground is about 220 m and 222 m a pixel.
        let (mx, my) = a_rectangle().image_mpp((1000, 500));
        assert!((mx - east_west / 1000.0).abs() < 1e-6);
        assert!((my - north_south / 500.0).abs() < 1e-6);
    }

    /// A keystoned set — a chart photographed at an angle — is not a
    /// parallelogram, and the error is stated in metres rather than hidden.
    #[test]
    fn a_keystoned_quad_is_approximate_and_says_by_how_much() {
        let mut corners = a_rectangle();
        // Pull one corner in along the top: the diagonals stop sharing a
        // midpoint.
        corners.top_right = GroundCorner::new(-6.0, 107.0);
        match corners.check() {
            GroundCheck::Approximate { error_m } => {
                assert!(error_m > 1_000.0, "the keystone is kilometres: {error_m}");
            }
            other => panic!("expected an approximation, got {other:?}"),
        }
    }

    /// The refusals, each in its own sentence — the operator's next action is
    /// different for each one.
    #[test]
    fn the_corners_that_cannot_place_a_chart_are_refused() {
        let mut out_of_range = a_rectangle();
        out_of_range.top_left = GroundCorner::new(-91.0, 106.0);
        assert!(matches!(out_of_range.check(), GroundCheck::Refused(_)));

        // Two ADJACENT corners swapped: the top edge runs one way and the
        // bottom the other, so the four points cross.
        let mut bowtie = a_rectangle();
        std::mem::swap(&mut bowtie.top_left, &mut bowtie.top_right);
        match bowtie.check() {
            GroundCheck::Refused(why) => assert!(why.contains("cross over"), "{why}"),
            other => panic!("expected a refusal, got {other:?}"),
        }

        let flat = GroundCorners::new(
            GroundCorner::new(-6.0, 106.0),
            GroundCorner::new(-6.0, 107.0),
            GroundCorner::new(-6.0, 108.0),
            GroundCorner::new(-6.0, 106.5),
        );
        match flat.check() {
            GroundCheck::Refused(why) => assert!(why.contains("one line"), "{why}"),
            other => panic!("expected a refusal, got {other:?}"),
        }

        let across_the_date_line = GroundCorners::new(
            GroundCorner::new(-6.0, 179.0),
            GroundCorner::new(-6.0, -179.0),
            GroundCorner::new(-7.0, -179.0),
            GroundCorner::new(-7.0, 179.0),
        );
        match across_the_date_line.check() {
            GroundCheck::Refused(why) => assert!(why.contains("antimeridian"), "{why}"),
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    /// The pixel map and the ground map are inverses: the fixture's whole
    /// test is that a marker at a known lat/lon lands on the picture pixel the
    /// corners say it does.
    #[test]
    fn a_latlon_lands_on_the_pixel_the_corners_name() {
        let image = (1000u32, 500u32);
        let corners = a_rectangle();
        // The four corners are the image's own four corners.
        let tl = corners.image_pixel(image, (-6.0, 106.0)).expect("a pixel");
        assert!(tl.0.abs() < 1e-6 && tl.1.abs() < 1e-6, "{tl:?}");
        let br = corners.image_pixel(image, (-7.0, 108.0)).expect("a pixel");
        assert!((br.0 - 1000.0).abs() < 1e-6 && (br.1 - 500.0).abs() < 1e-6, "{br:?}");
        // And the inverse agrees everywhere.
        for (u, v) in [(0.25, 0.5), (0.5, 0.5), (0.75, 0.1)] {
            let (lat, lon) = corners.pixel_at((u, v));
            let (px, py) = corners.image_pixel(image, (lat, lon)).expect("a pixel");
            assert!((px - u * 1000.0).abs() < 1e-6, "{px}");
            assert!((py - v * 500.0).abs() < 1e-6, "{py}");
        }
    }

    /// The camera's floor is the zoom that covers the frame, and its centre
    /// cannot leave the chart.
    #[test]
    fn the_camera_is_held_on_the_chart() {
        let corners = a_rectangle();
        let fit = corners.fit_zoom((800.0, 600.0));
        // At the fit zoom the chart is at least as big as the frame.
        let (x0, y0, x1, y1) = corners.bbox();
        let scale = 2f64.powf(fit);
        assert!((x1 - x0) * scale >= 800.0 - 1e-6);
        assert!((y1 - y0) * scale >= 600.0 - 1e-6);
        // A centre off the chart comes back onto it.
        let (lat, lon) = corners.clamp_center((10.0, 10.0));
        assert!(lat <= -6.0 && lat >= -7.0, "{lat}");
        assert!(lon >= 106.0 && lon <= 108.0, "{lon}");
        // And one already on it is left alone.
        let (lat, lon) = corners.clamp_center((-6.5, 107.0));
        assert!((lat + 6.5).abs() < 1e-9 && (lon - 107.0).abs() < 1e-9);
    }

    /// The style is MapLibre's own spec: an `image` source in TL, TR, BR, BL
    /// order over one raster layer, with the console's night behind it.
    #[test]
    fn the_style_places_the_image_by_its_corners() {
        let style: serde_json::Value =
            serde_json::from_str(&a_rectangle().style_json("Nautical Jakarta")).expect("json");
        assert_eq!(style["version"], 8);
        assert_eq!(style["sources"]["ground"]["type"], "image");
        assert_eq!(style["sources"]["ground"]["url"], GROUND_IMAGE_URL);
        let coords = style["sources"]["ground"]["coordinates"]
            .as_array()
            .expect("four pairs");
        assert_eq!(coords.len(), 4);
        // [lon, lat] — the style's own order, not the console's.
        assert_eq!(coords[0][0], 106.0);
        assert_eq!(coords[0][1], -6.0);
        assert_eq!(coords[1][0], 108.0);
        assert_eq!(coords[2][1], -7.0);
        assert_eq!(coords[3][0], 106.0);
        let layers = style["layers"].as_array().expect("layers");
        assert_eq!(layers[0]["type"], "background");
        assert_eq!(layers[1]["type"], "raster");
        assert_eq!(layers[1]["source"], "ground");
    }

    /// A ground survives a save and a read, a broken record is skipped rather
    /// than fatal, and a delete takes its picture with it.
    #[test]
    fn a_ground_round_trips_through_its_directory() {
        let dir = std::env::temp_dir().join(format!(
            "tfg-grounds-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let record = GroundRecord {
            slug: "nautical-jakarta".to_string(),
            name: "Nautical Jakarta".to_string(),
            corners: Some(a_rectangle()),
            image_width: 1000,
            image_height: 500,
            source_name: "Buku Petunjuk.png".to_string(),
            imported_at: "2026-11-08T10:00:00+07:00".to_string(),
        };
        std::fs::create_dir_all(dir.join(&record.slug)).expect("ground dir");
        std::fs::write(record.image_path(&dir), b"not really a png").expect("image");
        record.save(&dir).expect("saved");

        let read = GroundRecord::load(&dir, "nautical-jakarta").expect("read back");
        assert_eq!(read, record);
        assert!(read.style().is_some(), "a calibrated ground draws");
        assert_eq!(GroundRecord::list(&dir), vec![record.clone()]);

        // A record that is not this shape is skipped, not fatal.
        std::fs::write(dir.join("broken").join("ground.json"), "{not json")
            .or_else(|_| {
                std::fs::create_dir_all(dir.join("broken"))?;
                std::fs::write(dir.join("broken").join("ground.json"), "{not json")
            })
            .expect("broken record");
        assert_eq!(GroundRecord::list(&dir).len(), 1, "the broken one is skipped");

        // An uncalibrated ground has no style to draw.
        let mut uncalibrated = record.clone();
        uncalibrated.corners = None;
        assert!(uncalibrated.style().is_none());

        GroundRecord::remove(&dir, &record.slug).expect("removed");
        assert!(!dir.join(&record.slug).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An imported picture becomes an UNCALIBRATED ground: the image is
    /// re-encoded into its own folder, the record knows its size, and nothing
    /// claims a georeference nobody has read yet.
    #[test]
    fn an_imported_picture_becomes_an_uncalibrated_ground() {
        let dir = std::env::temp_dir().join(format!(
            "tfg-ground-import-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("grounds dir");
        // The chart this repo carries for its own tests.
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/grounds/jakarta-bay/image.png");
        let record = import_image(&source, &dir).expect("imported");
        assert_eq!(record.slug, "image");
        assert_eq!(record.name, "image");
        assert_eq!((record.image_width, record.image_height), (1024, 768));
        assert!(record.corners.is_none(), "no corners are invented");
        assert!(record.style().is_none(), "and it cannot be drawn yet");
        let image = GroundRecord::image_in(&dir.join(&record.slug));
        assert!(image.is_file(), "the picture was written beside the record");
        assert_eq!(GroundRecord::list(&dir), vec![record.clone()]);

        // A second import of the same file gets its own folder.
        let again = import_image(&source, &dir).expect("imported twice");
        assert_eq!(again.slug, "image-2");
        assert_eq!(GroundRecord::list(&dir).len(), 2);

        // What is not a picture is a sentence, and leaves nothing behind.
        let junk = dir.join("notes.png");
        std::fs::write(&junk, b"this is not a picture").expect("junk");
        let refused = import_image(&junk, &dir).expect_err("refused");
        assert!(refused.contains("not an image"), "{refused}");
        assert_eq!(GroundRecord::list(&dir).len(), 2, "nothing half-imported");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The caps are a sentence and a downscale, not a guess: a picture past the
    /// megapixel ceiling is REFUSED (nothing is written), and one that is only
    /// too LONG is downscaled to the edge rather than thrown away, because a
    /// panoramic strip of coast is a real chart.
    #[test]
    fn the_caps_refuse_what_is_too_big_and_downscale_what_is_only_too_long() {
        let dir = std::env::temp_dir().join(format!(
            "tfg-ground-caps-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("grounds dir");

        // 4200 x 4000 is 16.8 megapixels: past the ceiling (16 MP), and past
        // the edge too — but the ceiling is what answers, because a picture
        // that big is a picture that will cost a second of import.
        let mut wide = image::RgbaImage::new(4200, 4000);
        wide.put_pixel(10, 10, image::Rgba([255, 0, 0, 255]));
        let big = dir.join("big.png");
        wide.save(&big).expect("save big");
        let refused = import_image(&big, &dir).expect_err("refused");
        assert!(refused.contains("16 megapixels"), "{refused}");
        assert!(!GroundRecord::list(&dir).iter().any(|g| g.slug == "big"));

        // A 5000 x 100 strip is 0.5 megapixels and 5000 on its long edge: it is
        // downscaled to the edge and kept.
        let mut strip = image::RgbaImage::new(5000, 100);
        strip.put_pixel(10, 10, image::Rgba([0, 255, 0, 255]));
        let long = dir.join("strip.png");
        strip.save(&long).expect("save strip");
        let record = import_image(&long, &dir).expect("imported");
        assert_eq!(record.image_width, 4096, "downscaled to the edge");
        assert!(record.image_height < 100);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The panel's preview is the chart, upright and small: a georeference is
    /// read OFF the picture, so a card that could not show one would be a form
    /// of eight numbers about something nobody can see.
    #[test]
    fn the_preview_is_the_chart_scaled_for_the_card() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/grounds/jakarta-bay/image.png");
        let (w, h, rgba) = preview_rgba(&source, 320).expect("a preview");
        assert!(w <= 320 && h <= 320, "{w}x{h}");
        assert_eq!((w, h), (320, 240), "the chart's own aspect, kept");
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        // Not blank: the fixture's sea has colour in it.
        assert!(rgba.chunks_exact(4).any(|px| px[2] > 20), "the picture drew");
        assert!(preview_rgba(Path::new("/nonexistent/x.png"), 320).is_err());
    }

    /// The lightbox: a chart placed on the map yields corners that place it
    /// back there, and moving or sizing it moves those corners with it.
    #[test]
    fn a_traced_chart_yields_the_corners_that_place_it() {
        let image = (1000u32, 750u32);
        let corners = a_rectangle();
        let trace = GroundTrace::from_corners(&corners, image).expect("a north-up chart");
        // The placement's corners are the ones it started from.
        let back = trace.corners();
        for (a, b) in back.all().iter().zip(corners.all().iter()) {
            assert!((a.lat - b.lat).abs() < 1e-9, "{a:?} vs {b:?}");
            assert!((a.lon - b.lon).abs() < 1e-9);
        }
        // Dragging it east moves every corner east by the same ground: half a
        // world pixel at zoom 0 is half of one 512th of the earth's turn.
        let moved = trace.moved(0.5, 0.0);
        let east = moved.corners();
        let want = corners.top_left.lon + 0.5 / 512.0 * 360.0;
        assert!((east.top_left.lon - want).abs() < 1e-9, "{:?}", east.top_left);
        // Sizing it up keeps the CENTRE — in world pixels, because a corner
        // latitude's average is not the Mercator centre — and widens the chart.
        let bigger = trace.scaled(2.0);
        let centre = |t: &GroundTrace| {
            let ((x0, y0), (x1, y1)) = t.world_rect();
            ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
        };
        let (before, after) = (centre(&trace), centre(&bigger));
        assert!((before.0 - after.0).abs() < 1e-9 && (before.1 - after.1).abs() < 1e-9);
        let (w0, _) = trace.world_size();
        let (w1, _) = bigger.world_size();
        assert!((w1 - w0 * 2.0).abs() < 1e-9, "twice as wide");
    }

    /// A trace started with no corners covers about half the viewport, centred
    /// on the camera — the honest guess for a chart nobody has placed.
    #[test]
    fn an_unplaced_trace_starts_centred_and_visible() {
        let trace = GroundTrace::centred((1000, 750), (-6.5, 107.0), 9.0, (1600.0, 900.0));
        let (w, _) = trace.world_size();
        let frame_px = w * 2f64.powf(9.0);
        assert!(
            (frame_px - 800.0).abs() < 1.0,
            "half the viewport's width: {frame_px}"
        );
        // Its centre is the camera's ground.
        let corners = trace.corners();
        let mid_lat = (corners.top_left.lat + corners.bottom_right.lat) / 2.0;
        let mid_lon = (corners.top_left.lon + corners.bottom_right.lon) / 2.0;
        assert!((mid_lat + 6.5).abs() < 0.01, "{mid_lat}");
        assert!((mid_lon - 107.0).abs() < 0.01, "{mid_lon}");
    }

    /// A turned chart has no origin-and-scale placement, and the trace says so
    /// rather than straightening it silently.
    #[test]
    fn a_turned_chart_has_no_trace_to_start_from() {
        assert!(GroundTrace::from_corners(&a_turned_rectangle(), (1000, 500)).is_none());
    }

    #[test]
    fn a_slug_is_a_directory_name() {
        assert_eq!(slugify("Nautical Jakarta"), "nautical-jakarta");
        assert_eq!(slugify("  peta/2026 (final)  "), "peta-2026-final");
        assert_eq!(slugify("***"), "ground");
        assert!(!slugify("../../etc/passwd").contains('/'));
    }
}
