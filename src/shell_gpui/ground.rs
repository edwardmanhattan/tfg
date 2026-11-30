//! The GROUND card: chart records, import, tracing and the map swap.
//!
//! The state fields still live on `IslandDemo`; this module owns their
//! behaviour and the card's text fields. Keeping the transitions here makes
//! the chart workflow testable without navigating the whole shell.

use super::*;

/// The ground panel's text fields, in the panel's own order: the four corners
/// clockwise from the top left, and the name.
///
/// Text rather than numbers, because a half-typed coordinate is a real state
/// and a field that snapped to zero would place the chart at the Gulf of
/// Guinea. Parsed once, on SAVE, where a bad value can be answered with a
/// sentence.
#[derive(Clone, Debug, Default)]
pub(super) struct GroundFields {
    pub top_left_lat: String,
    pub top_left_lon: String,
    pub top_right_lat: String,
    pub top_right_lon: String,
    pub bottom_right_lat: String,
    pub bottom_right_lon: String,
    pub bottom_left_lat: String,
    pub bottom_left_lon: String,
    pub name: String,
}

impl GroundFields {
    /// The corners these fields spell, or the reason they do not.
    ///
    /// Empty means "not calibrated yet" and is a valid answer (`Ok(None)`):
    /// an imported picture is a ground before anybody has read its corners.
    /// Half-filled is NOT — four corners or none.
    pub(super) fn corners(&self) -> Result<Option<crate::ground::GroundCorners>, String> {
        let pairs = [
            ("top left", &self.top_left_lat, &self.top_left_lon),
            ("top right", &self.top_right_lat, &self.top_right_lon),
            ("bottom right", &self.bottom_right_lat, &self.bottom_right_lon),
            ("bottom left", &self.bottom_left_lat, &self.bottom_left_lon),
        ];
        if pairs
            .iter()
            .all(|(_, lat, lon)| lat.trim().is_empty() && lon.trim().is_empty())
        {
            return Ok(None);
        }
        let mut corners = Vec::new();
        for (name, lat, lon) in pairs {
            if lat.trim().is_empty() || lon.trim().is_empty() {
                return Err(format!(
                    "the {name} corner needs both a latitude and a longitude"
                ));
            }
            let lat = lat.trim().parse::<f64>().map_err(|_| {
                format!("the {name} corner's latitude is not a number")
            })?;
            let lon = lon.trim().parse::<f64>().map_err(|_| {
                format!("the {name} corner's longitude is not a number")
            })?;
            corners.push(crate::ground::GroundCorner::new(lat, lon));
        }
        Ok(Some(crate::ground::GroundCorners::new(
            corners[0], corners[1], corners[2], corners[3],
        )))
    }

    /// Fill these fields from a record, or clear them.
    pub(super) fn seed(&mut self, record: Option<&crate::ground::GroundRecord>) {
        *self = Self::default();
        let Some(record) = record else {
            return;
        };
        self.name = record.name.clone();
        let Some(corners) = record.corners else {
            return;
        };
        let a = corners.all();
        let put = |slot: &mut String, value: f64| *slot = format!("{value:.6}");
        put(&mut self.top_left_lat, a[0].lat);
        put(&mut self.top_left_lon, a[0].lon);
        put(&mut self.top_right_lat, a[1].lat);
        put(&mut self.top_right_lon, a[1].lon);
        put(&mut self.bottom_right_lat, a[2].lat);
        put(&mut self.bottom_right_lon, a[2].lon);
        put(&mut self.bottom_left_lat, a[3].lat);
        put(&mut self.bottom_left_lon, a[3].lon);
    }
}

impl IslandDemo {
    /// Ask for the chart's picture when the card is up and holding a record
    /// whose picture it does not have.
    ///
    /// Single-flight and once per slug: a decode is not free, and a surface
    /// that asked per frame would decode a chart sixty times a second.
    pub(super) fn note_ground_preview(&mut self) {
        if !self.ground_open && self.ground_trace.is_none() {
            return;
        }
        let Some(slug) = self.ground_pick.as_ref().map(|g| g.slug.clone()) else {
            return;
        };
        if self.ground_preview_asked.as_deref() == Some(slug.as_str()) {
            return;
        }
        if self
            .ground_preview
            .as_ref()
            .is_some_and(|(have, _)| *have == slug)
        {
            return;
        }
        self.ground_preview_asked = Some(slug.clone());
        let _ = self.order_tx.send(ToBinary::ReadGroundPicture { slug });
    }

    /// Re-fit the chart once the window has told the console how big it is.
    ///
    /// The construction-time fit uses the DESIGN size (800x600): the window's
    /// real pixels arrive with the first frame, and a chart fitted to the
    /// wrong frame covers half of it. So the opening view follows the settled
    /// size ONCE — until the operator moves the camera, which is the point at
    /// which the view is theirs and not the chart's.
    pub(super) fn settle_ground_home(&mut self, cx: &mut Context<Self>) {
        if self.map_moved || self.ground_corners().is_none() {
            return;
        }
        if self.map_px == (0, 0) {
            return;
        }
        let Some((center, zoom)) = self.ground_home() else {
            return;
        };
        if (self.map_zoom - zoom).abs() < 0.01 && self.map_center == center {
            return;
        }
        self.move_camera(center, zoom, cx);
    }

    /// The chart's name, for the band's readout. `None` on the standard chart,
    /// which is what keeps the band byte-identical when there is no custom
    /// ground.
    pub(super) fn ground_tag(&self) -> Option<String> {
        let ground = self.ground.as_ref()?;
        let name: String = ground.name.chars().take(18).collect();
        Some(name.to_uppercase())
    }

    /// Open the GROUND card, on the chart in force (or the first stored one).
    pub(super) fn open_ground_panel(&mut self, cx: &mut Context<Self>) {
        self.open_only(WhichPanel::Ground);
        let pick = self
            .ground
            .clone()
            .or_else(|| self.grounds.first().cloned());
        self.edit_ground(pick);
        cx.notify();
    }

    /// Point the panel's fields at one record (or at nothing), and clear the
    /// line: an edit starts with no verdict on it.
    pub(super) fn edit_ground(&mut self, record: Option<crate::ground::GroundRecord>) {
        self.ground_fields.seed(record.as_ref());
        self.ground_pick = record;
        self.ground_status = Status::default();
        // The card asks for the new pick's picture on the next frame.
        self.ground_preview_asked = None;
    }

    /// Ask the binary for one picture as a new ground.
    pub(super) fn import_ground(&mut self, cx: &mut Context<Self>) {
        let path = self.ground_path.trim().to_string();
        if path.is_empty() {
            self.ground_status = Status::bad("name the image file first".to_string());
            cx.notify();
            return;
        }
        self.ground_status = Status::pending("reading the image\u{2026}".to_string());
        let _ = self.order_tx.send(ToBinary::ImportGround { path });
        cx.notify();
    }

    /// Open the desktop's file chooser for a picture.
    pub(super) fn pick_ground_image(&mut self, cx: &mut Context<Self>) {
        self.ground_status = Status::pending("choosing a file\u{2026}".to_string());
        let _ = self.order_tx.send(ToBinary::PickGroundImage);
        cx.notify();
    }

    /// `TFG_GROUND_TRACE=1` starts one trace for a headless capture.
    ///
    /// Once, and only once the map has a size: a capture cannot drag a chart
    /// onto a coastline, so the seed opens the state the operator would reach.
    pub(super) fn note_trace_seed(&mut self, cx: &mut Context<Self>) {
        if self.trace_seed_done || self.ground_trace.is_some() {
            return;
        }
        if std::env::var("TFG_GROUND_TRACE").as_deref() != Ok("1") {
            return;
        }
        if self.map_dims.0 <= 0.0 {
            return;
        }
        // The chart in use, else the first one this machine holds: a capture
        // of tracing is a capture of a chart being FITTED to the standard map,
        // and that chart is in the library rather than in force.
        let Some(chart) = self
            .ground
            .clone()
            .or_else(|| self.grounds.first().cloned())
        else {
            return;
        };
        self.trace_seed_done = true;
        self.ground_pick = Some(chart);
        self.start_trace(cx);
    }

    /// START TRACING the chart the card is editing: draw it over the map and
    /// let the operator fit it.
    ///
    /// A calibrated chart starts from its own corners, so tracing is also the
    /// way to NUDGE a ground rather than only to create one. An uncalibrated
    /// one starts centred on the camera at about half the viewport.
    pub(super) fn start_trace(&mut self, cx: &mut Context<Self>) {
        let Some(record) = self.ground_pick.clone().or_else(|| self.ground.clone()) else {
            self.ground_status =
                Status::bad("choose a chart first \u{2014} tracing needs a picture".to_string());
            cx.notify();
            return;
        };
        // The card's chart is the trace's chart: one slug, one preview, one
        // record.
        self.ground_pick = Some(record.clone());
        let image = (record.image_width.max(1), record.image_height.max(1));
        let (vw, vh) = if self.map_dims.0 > 0.0 && self.map_dims.1 > 0.0 {
            (f64::from(self.map_dims.0), f64::from(self.map_dims.1))
        } else {
            (f64::from(self.map_px.0.max(1)), f64::from(self.map_px.1.max(1)))
        };
        let trace = record
            .corners
            .as_ref()
            .and_then(|corners| crate::ground::GroundTrace::from_corners(corners, image))
            .unwrap_or_else(|| {
                crate::ground::GroundTrace::centred(image, self.map_center, self.map_zoom, (vw, vh))
            });
        // A CHART THAT HAS CORNERS IS TRACED WHERE IT SITS: at the zoom that
        // covers it, centred on it. Starting at the console's own z11 would
        // show a sixth of the chart, which is not a place to check an
        // alignment.
        if let Some(corners) = record.corners.as_ref() {
            let (mw, mh) = if self.map_dims.0 > 0.0 && self.map_dims.1 > 0.0 {
                (f64::from(self.map_dims.0), f64::from(self.map_dims.1))
            } else {
                (f64::from(self.map_px.0.max(1)), f64::from(self.map_px.1.max(1)))
            };
            let zoom = corners.fit_zoom((mw, mh)).clamp(ZOOM_MIN, ZOOM_MAX);
            self.move_camera(corners.pixel_at((0.5, 0.5)), zoom, cx);
        }
        self.ground_trace = Some(trace);
        self.trace_drag = None;
        // The card gives the map back: the picture is what the operator has to
        // read now.
        self.ground_open = false;
        self.open_only(WhichPanel::None);
        self.build_trace_image(cx);
        self.ground_status = Status::neutral(
            "drag the chart onto its water, then shift+wheel to size it".to_string(),
        );
        cx.notify();
    }

    /// The traced chart, faded so the map reads through it.
    ///
    /// Faded HERE rather than by an element's opacity, because the picture is
    /// painted by a canvas and a canvas has no opacity of its own; the alpha is
    /// the honest way to do it, and it keeps the map legible under the chart
    /// being aligned to it.
    pub(super) fn build_trace_image(&mut self, cx: &mut Context<Self>) {
        let Some(trace) = self.ground_trace.as_ref() else {
            return;
        };
        let Some((slug, width, height, rgba)) = self.ground_preview_raw.clone() else {
            return;
        };
        if self.ground_pick.as_ref().map(|g| g.slug.clone()).as_deref() != Some(slug.as_str()) {
            return;
        }
        let _ = trace;
        // A PORTION of the alpha: the chart at full strength would hide the map
        // it is being fitted to, and at none of it there is nothing to fit.
        let mut faded = rgba;
        for px in faded.chunks_exact_mut(4) {
            px[3] = (u16::from(px[3]) * 130 / 255) as u8;
        }
        crate::map_gate::swizzle_rgba_to_bgra(&mut faded);
        let Some(buffer) = image::RgbaImage::from_raw(width, height, faded) else {
            return;
        };
        if let Some(old) = self.trace_image.take() {
            self.ground_preview_retired.push(old);
        }
        self.trace_image =
            Some(std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(
                buffer,
            )])));
        cx.notify();
    }

    /// THE LIGHTBOX: the traced chart, painted over the map at the placement
    /// the operator is holding.
    ///
    /// Painted in a canvas like the map picture and the markers, because that
    /// is the one seam this toolkit paints reliably at arbitrary rectangles —
    /// and because the chart must sit UNDER the markers: a hull the operator
    /// can see is a hull they can check the chart against.
    pub(super) fn trace_layer(&self, win_w: f32, win_h: f32) -> Option<AnyElement> {
        let image = self.trace_image.clone()?;
        let rect = self.trace_screen_rect(win_w, win_h)?;
        let ink = crate::view::RADAR_CYAN;
        Some(
            canvas(
                |bounds, _, _| bounds,
                move |_, _, window, _| {
                    let _ = window.paint_image(
                        rect_bounds(rect),
                        Corners::all(px(0.0)),
                        image.clone(),
                        0,
                        false,
                    );
                    // The placement's own edge: the picture is faded, and its
                    // boundary is what the operator drags and sizes.
                    let b = rect_bounds(rect);
                    window.paint_quad(
                        fill(b, gpui::transparent_black())
                            .border_widths(px(1.0))
                            .border_color(rgba(ink)),
                    );
                },
            )
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .size_full()
            .into_any_element(),
        )
    }

    /// THE TRACE BAR: what is being fitted, the two gestures, and the two ways
    /// out.
    ///
    /// Its own island rather than a strip across the frame: this toolkit's
    /// stretched absolute elements paint their background and not their
    /// children (`map_chrome`'s record), and an island is the shape that
    /// paints.
    pub(super) fn trace_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(trace) = self.ground_trace.clone() else {
            return div().into_any_element();
        };
        let name = self
            .ground_pick
            .as_ref()
            .map(|g| g.name.clone())
            .unwrap_or_else(|| "the chart".to_string());
        let corner = trace.corners();
        let (east_west, north_south) = corner.extent_m();
        div()
            .id("trace-bar")
            .absolute()
            .top(px(COMMS_ISLAND_TOP))
            .left(px(10.0))
            .w(px(360.0))
            .bg(rgba(CONSOLE_NIGHT))
            .border(px(view::PANEL_EDGE))
            .border_color(rgba(RADAR_CYAN))
            .rounded(px(view::PANEL_RADIUS))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(view::PANEL_PAD))
            .on_scroll_wheel(swallow_wheel)
            .block_mouse_except_scroll()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(kit::mono_caps("TRACING", view::LABEL_PT, kit::MUTED_INK))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(view::FACE_HUMAN)
                            .text_size(px(view::pt(view::BODY_PT)))
                            .text_color(rgba(kit::VALUE_INK))
                            .child(name),
                    ),
            )
            .child(kit::remark(
                "drag the chart onto its water \u{00b7} shift+wheel to size it",
                kit::MUTED_INK,
            ))
            .child(
                div()
                    .w_full()
                    .child(kit::machine(
                        format!(
                            "{:.1} x {:.1} km",
                            east_west / 1000.0,
                            north_south / 1000.0
                        ),
                        view::MACHINE_PT,
                        kit::MUTED_INK,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("trace-smaller")
                            .cursor_pointer()
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(trace) = view.ground_trace.clone() {
                                    view.ground_trace = Some(trace.scaled(0.9));
                                    view.trace_drag = None;
                                    cx.notify();
                                }
                            }))
                            .child(button("\u{2212}", true, false, false)),
                    )
                    .child(
                        div()
                            .id("trace-bigger")
                            .cursor_pointer()
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(trace) = view.ground_trace.clone() {
                                    view.ground_trace = Some(trace.scaled(1.1));
                                    view.trace_drag = None;
                                    cx.notify();
                                }
                            }))
                            .child(button("+", true, false, false)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("trace-apply")
                            .cursor_pointer()
                            .on_click(cx.listener(|view, _, _, cx| view.apply_trace(cx)))
                            .child(button("APPLY", false, false, false)),
                    )
                    .child(
                        div()
                            .id("trace-cancel")
                            .cursor_pointer()
                            .on_click(cx.listener(|view, _, _, cx| view.cancel_trace(cx)))
                            .child(button("CANCEL", true, false, false)),
                    ),
            )
            .into_any_element()
    }

    /// The traced chart's own rectangle on the window, when one is being
    /// traced. One function, because the paint and the hit test must agree.
    pub(super) fn trace_screen_rect(&self, win_w: f32, win_h: f32) -> Option<crate::map_geometry::Rect> {
        let trace = self.ground_trace.as_ref()?;
        let (mw, mh) = (f64::from(self.map_dims.0), f64::from(self.map_dims.1));
        if mw <= 0.0 || mh <= 0.0 {
            return None;
        }
        let ((x0, y0), (x1, y1)) = trace.world_rect();
        let (lat0, lon0) = crate::map_geometry::world_latlon(x0, y0, 0.0);
        let (lat1, lon1) = crate::map_geometry::world_latlon(x1, y1, 0.0);
        let (ax, ay) = map_geometry::project_mercator(
            lat0,
            lon0,
            self.map_center,
            self.map_zoom,
            mw,
            mh,
        );
        let (bx, by) = map_geometry::project_mercator(
            lat1,
            lon1,
            self.map_center,
            self.map_zoom,
            mw,
            mh,
        );
        let (s, ox, oy) = map_view(mw, mh, f64::from(win_w), f64::from(win_h));
        if s <= 0.0 {
            return None;
        }
        Some(crate::map_geometry::Rect {
            x: ox + ax * s,
            y: oy + ay * s,
            w: (bx - ax) * s,
            h: (by - ay) * s,
        })
    }

    /// One pointer delta in WINDOW points as a delta in world pixels at zoom 0.
    ///
    /// The chain is window → frame (the cover's uniform scale) → world (the
    /// camera's zoom), which is the same chain the markers are placed by; a
    /// second copy of it is how a dragged chart drifts from the pointer.
    pub(super) fn window_delta_to_world(&self, dx: f64, dy: f64, win_w: f32, win_h: f32) -> (f64, f64) {
        let (mw, mh) = (f64::from(self.map_dims.0), f64::from(self.map_dims.1));
        if mw <= 0.0 || mh <= 0.0 {
            return (0.0, 0.0);
        }
        let (s, _, _) = map_view(mw, mh, f64::from(win_w), f64::from(win_h));
        if s <= 0.0 {
            return (0.0, 0.0);
        }
        let factor = s * 2f64.powf(self.map_zoom);
        (dx / factor, dy / factor)
    }

    /// APPLY a trace: its corners become the record's, are written, and the
    /// chart goes on the map.
    ///
    /// **One gesture from picture to ground.** The operator fitted the chart;
    /// asking them to then type what they just aligned would be asking them to
    /// do the work twice.
    pub(super) fn apply_trace(&mut self, cx: &mut Context<Self>) {
        let (Some(trace), Some(mut record)) = (self.ground_trace.clone(), self.ground_pick.clone())
        else {
            return;
        };
        let corners = trace.corners();
        if let crate::ground::GroundCheck::Refused(why) = corners.check() {
            self.ground_status = Status::bad(why);
            cx.notify();
            return;
        }
        record.corners = Some(corners);
        self.ground_fields.seed(Some(&record));
        self.remember_ground(&record);
        self.ground_trace = None;
        self.trace_image = None;
        self.trace_drag = None;
        let _ = self
            .order_tx
            .send(ToBinary::SaveGround { record: record.clone() });
        self.use_ground(record, cx);
        cx.notify();
    }

    /// Put the trace away and leave the record as it was.
    pub(super) fn cancel_trace(&mut self, cx: &mut Context<Self>) {
        self.ground_trace = None;
        self.trace_image = None;
        self.trace_drag = None;
        self.ground_status = Status::neutral("the chart was not placed".to_string());
        cx.notify();
    }

    /// Write the panel's name and corners into the record on disk.
    pub(super) fn save_ground(&mut self, cx: &mut Context<Self>) {
        let Some(mut record) = self.ground_pick.clone() else {
            self.ground_status = Status::bad("import an image first".to_string());
            cx.notify();
            return;
        };
        let corners = match self.ground_fields.corners() {
            Ok(corners) => corners,
            Err(why) => {
                self.ground_status = Status::bad(why);
                cx.notify();
                return;
            }
        };
        if let Some(corners) = &corners {
            match corners.check() {
                crate::ground::GroundCheck::Refused(why) => {
                    self.ground_status = Status::bad(why);
                    cx.notify();
                    return;
                }
                crate::ground::GroundCheck::Approximate { error_m } => {
                    // SAVED, but the operator is told: the console can place
                    // this chart only approximately, and a marker may sit that
                    // far from its own feature at the centre.
                    self.ground_status = Status::good(format!(
                        "the corners are not a rectangle \u{2014} markers may sit up to \
                         {:.0} m off at the centre",
                        error_m
                    ));
                }
                crate::ground::GroundCheck::Exact => {
                    self.ground_status = Status::pending("saving\u{2026}".to_string());
                }
            }
        } else {
            self.ground_status =
                Status::bad("set all four corners before the chart can be drawn".to_string());
        }
        let name = self.ground_fields.name.trim().to_string();
        if !name.is_empty() {
            record.name = name;
        }
        record.corners = corners;
        let _ = self.order_tx.send(ToBinary::SaveGround { record });
        cx.notify();
    }

    /// Put a ground on the map.
    pub(super) fn use_ground(&mut self, record: crate::ground::GroundRecord, cx: &mut Context<Self>) {
        if record.corners.is_none() {
            self.ground_status =
                Status::bad("this ground has no corners yet \u{2014} save them first".to_string());
            cx.notify();
            return;
        }
        self.ground_prev = self.ground.clone();
        // The console can only say it ASKED: the swap is the map thread's and
        // its only answer is a failure. A sentence that waited for a success
        // nobody sends would sit on "drawing…" for the life of the session.
        self.ground_status = Status::good(format!("using {}", record.name));
        let slug = record.slug.clone();
        self.ground = Some(record);
        self.save_settings();
        let _ = self.order_tx.send(ToBinary::SetGround { slug: Some(slug) });
        // "USE THIS CHART" MEANS SHOW IT: the whole of it, centred. Leaving
        // the camera where it was would put the operator on a patch of the new
        // chart at the old chart's zoom.
        if let Some((center, zoom)) = self.ground_home() {
            self.move_camera(center, zoom, cx);
        }
        cx.notify();
    }

    /// Give the map back to the standard chart.
    pub(super) fn standard_ground(&mut self, cx: &mut Context<Self>) {
        self.ground_prev = self.ground.clone();
        self.ground = None;
        self.ground_status = Status::good("the standard chart".to_string());
        self.save_settings();
        let _ = self.order_tx.send(ToBinary::SetGround { slug: None });
        cx.notify();
    }

    /// Take a ground off this machine.
    pub(super) fn delete_ground(&mut self, slug: String, cx: &mut Context<Self>) {
        self.ground_deleting = Some(slug.clone());
        self.ground_status = Status::pending("removing\u{2026}".to_string());
        let _ = self.order_tx.send(ToBinary::DeleteGround { slug });
        cx.notify();
    }

    /// One answer for the panel: a file operation's record, or a failed swap.
    ///
    /// **A refused swap puts the CLAIM back.** The map thread keeps the style
    /// it had, so the panel must not go on saying the other chart is in force —
    /// a surface that contradicts the picture is worse than a sentence about
    /// why the swap failed.
    pub(super) fn apply_ground_event(&mut self, event: crate::ground::GroundEvent, cx: &mut Context<Self>) {
        match event {
            crate::ground::GroundEvent::Record { op, record } => match op {
                crate::ground::GroundOp::Imported => {
                    if let Some(record) = record {
                        self.remember_ground(&record);
                        self.edit_ground(Some(record.clone()));
                        self.ground_status = Status::good(
                            "imported \u{2014} read its four corners off the chart".to_string(),
                        );
                    }
                }
                crate::ground::GroundOp::Saved => {
                    if let Some(record) = record {
                        self.remember_ground(&record);
                        let was_active = self
                            .ground
                            .as_ref()
                            .is_some_and(|g| g.slug == record.slug);
                        self.edit_ground(Some(record.clone()));
                        if was_active {
                            // The chart in force changed its corners or its
                            // name: ask the map for it again, or it would go on
                            // drawing the old picture under the new record.
                            let slug = record.slug.clone();
                            self.ground = Some(record);
                            self.save_settings();
                            let _ = self.order_tx.send(ToBinary::SetGround { slug: Some(slug) });
                        }
                        if self.ground_status.is_empty() {
                            self.ground_status = Status::good("saved".to_string());
                        }
                    }
                }
                crate::ground::GroundOp::Deleted => {
                    let slug = self.ground_deleting.take();
                    if let Some(slug) = slug {
                        self.grounds.retain(|g| g.slug != slug);
                        if self.ground.as_ref().is_some_and(|g| g.slug == slug) {
                            self.ground = None;
                            self.save_settings();
                            let _ = self.order_tx.send(ToBinary::SetGround { slug: None });
                        }
                        if self.ground_pick.as_ref().is_some_and(|g| g.slug == slug) {
                            let next = self.grounds.first().cloned();
                            self.edit_ground(next);
                        }
                    }
                    self.ground_status = Status::good("removed".to_string());
                }
            },
            crate::ground::GroundEvent::Picked { path } => match path {
                Some(path) => {
                    // The chosen file goes through the SAME import as a typed
                    // one: the dialog is a way of naming a path, not a second
                    // import.
                    self.ground_path = path;
                    self.import_ground(cx);
                }
                None => {
                    self.ground_status = Status::neutral("no file chosen".to_string());
                }
            },
            crate::ground::GroundEvent::Picture {
                slug,
                width,
                height,
                mut rgba,
            } => {
                // The card keeps one picture, and the answer is only this
                // card's if it is the chart being edited.
                if self.ground_pick.as_ref().map(|g| g.slug.clone()).as_deref() != Some(&slug) {
                    return;
                }
                // THE PIXELS ARE KEPT: a RenderImage cannot be read back, and
                // the trace needs the same picture faded. The copy is taken
                // BEFORE the swizzle, because the card's is BGRA and the trace's
                // is built from RGBA.
                self.ground_preview_raw = Some((slug.clone(), width, height, rgba.clone()));
                if self.ground_trace.is_some() {
                    self.build_trace_image(cx);
                }
                crate::map_gate::swizzle_rgba_to_bgra(&mut rgba);
                let Some(buffer) = image::RgbaImage::from_raw(width, height, rgba) else {
                    return;
                };
                let image = std::sync::Arc::new(gpui::RenderImage::new([image::Frame::new(
                    buffer,
                )]));
                if let Some((_, old)) = self.ground_preview.take() {
                    self.ground_preview_retired.push(old);
                }
                self.ground_preview = Some((slug, image));
            }
            crate::ground::GroundEvent::Refused(why) => {
                self.ground = self.ground_prev.take();
                self.save_settings();
                self.ground_status = Status::bad(why);
            }
        }
        cx.notify();
    }

    /// File a record in the shell's list, replacing the one with its slug.
    pub(super) fn remember_ground(&mut self, record: &crate::ground::GroundRecord) {
        self.grounds.retain(|g| g.slug != record.slug);
        self.grounds.push(record.clone());
        self.grounds.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }
}
