//! A read-only raster surface. Decoding stays off the UI thread, and only
//! visible panes retain decoded pixels. Project images never enter the URL loader.
use super::*;
use editor::Surface;
use gpui::{Bounds, Point, RenderImage, Size, canvas, fill, point, size};
use image::{DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::{cell::Cell, io::Cursor, path::Path, rc::Rc};

struct Picture {
    pixels: Arc<RenderImage>,
    width: u32,
    height: u32,
    bytes: usize,
    format: &'static str,
    transparent: bool,
    colors: Vec<u32>,
}

impl Picture {
    fn decode(data: Vec<u8>) -> Result<Self, String> {
        Self::decode_at_size(data, false)
    }
    fn decode_at_size(data: Vec<u8>, thumbnail: bool) -> Result<Self, String> {
        let bytes = data.len();
        let format = image::guess_format(&data).map_err(|_| {
            "Unrecognized or damaged image. Use PNG, JPEG, WebP, GIF, BMP, TIFF or ICO.".to_owned()
        })?;
        let name = match format {
            ImageFormat::Png => "PNG",
            ImageFormat::Jpeg => "JPEG",
            ImageFormat::WebP => "WebP",
            ImageFormat::Gif => "GIF",
            ImageFormat::Bmp => "BMP",
            ImageFormat::Tiff => "TIFF",
            ImageFormat::Ico => "ICO",
            _ => {
                return Err(
                    "Supported formats are PNG, JPEG, WebP, GIF, BMP, TIFF and ICO.".into(),
                );
            }
        };
        let mut reader = ImageReader::with_format(Cursor::new(data), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(decode_error)?;
        let (width, height) = decoder.dimensions();
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 16_777_216 {
            return Err("The image exceeds the 16 megapixel preview limit.".into());
        }
        let orientation = decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut image = DynamicImage::from_decoder(decoder).map_err(decode_error)?;
        image.apply_orientation(orientation);
        if thumbnail {
            image = image.thumbnail(640, 440);
        }
        let mut pixels = image.into_rgba8();
        let (width, height) = pixels.dimensions();
        let colors = palette(&pixels);
        let mut transparent = false;
        // GPUI's atlas uses BGRA. Keep the source bytes on disk untouched.
        for pixel in pixels.pixels_mut() {
            transparent |= pixel[3] != 255;
            pixel.0.swap(0, 2);
        }
        Ok(Self {
            pixels: Arc::new(RenderImage::new([Frame::new(pixels)])),
            width,
            height,
            bytes,
            format: name,
            transparent,
            colors,
        })
    }

    fn dimensions(&self) -> String {
        format!("{} × {} px", self.width, self.height)
    }

    fn file_size(&self) -> String {
        if self.bytes >= 1024 * 1024 {
            format!("{:.1} MiB", self.bytes as f32 / 1_048_576.)
        } else if self.bytes >= 1024 {
            format!("{:.1} KiB", self.bytes as f32 / 1024.)
        } else {
            format!("{} B", self.bytes)
        }
    }
}

pub(super) fn thumbnail(bytes: Vec<u8>) -> Option<Arc<RenderImage>> {
    Some(Picture::decode_at_size(bytes, true).ok()?.pixels)
}

fn decode_error(error: image::ImageError) -> String {
    match error {
        image::ImageError::Limits(_) => {
            "This image exceeds the dimensions or memory limit for previews.".into()
        }
        _ => {
            "The image is incomplete or could not be decoded. Check the file and reload it.".into()
        }
    }
}

// Sample an even grid so large photographs and 16 px icons cost about the
// same to inspect. Each displayed swatch is a real pixel, never transparent.
fn palette(pixels: &image::RgbaImage) -> Vec<u32> {
    let mut buckets = [(0_u32, [0_u8; 3]); 512];
    let step = ((pixels.width() as f64 * pixels.height() as f64 / 32768.)
        .sqrt()
        .ceil() as usize)
        .max(1);
    for y in (0..pixels.height()).step_by(step) {
        for x in (0..pixels.width()).step_by(step) {
            let [r, g, b, a] = pixels.get_pixel(x, y).0;
            if a < 128 {
                continue;
            }
            let i = (usize::from(r >> 5) << 6) | (usize::from(g >> 5) << 3) | usize::from(b >> 5);
            buckets[i].0 += 1;
            buckets[i].1 = [r, g, b];
        }
    }
    buckets.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
    let mut chosen: Vec<[u8; 3]> = vec![];
    for (weight, color) in buckets {
        if weight == 0 || chosen.len() == 5 {
            break;
        }
        if chosen.iter().all(|c| {
            c.iter()
                .zip(color)
                .map(|(&a, b)| i32::from(a.abs_diff(b)).pow(2))
                .sum::<i32>()
                >= 40 * 40
        }) {
            chosen.push(color);
        }
    }
    chosen
        .into_iter()
        .map(|[r, g, b]| u32::from_be_bytes([0, r, g, b]))
        .collect()
}

#[derive(Default)]
enum Load {
    #[default]
    Idle,
    Pending(Arc<()>),
    Ready(Picture),
    Failed(String),
}

#[derive(Default)]
pub(super) struct ImageTab {
    state: Load,
    views: [Rc<Cell<Viewport>>; 2],
    copied: Option<u32>,
}

#[derive(Clone, Copy, Default)]
struct Viewport {
    area: Bounds<Pixels>,
    natural: Size<Pixels>,
    zoom: Option<f32>,
    offset: Point<Pixels>,
    drag: Option<Point<Pixels>>,
}

#[derive(Clone, Copy)]
pub(super) enum Zoom {
    Fit,
    Actual,
    By(f32),
}

impl Viewport {
    fn scale(&self) -> f32 {
        self.zoom.unwrap_or_else(|| {
            let inner = self.area.inset(px(22.));
            (inner.size.width / self.natural.width)
                .min(inner.size.height / self.natural.height)
                .clamp(0.001, 1.)
        })
    }

    fn clamp(&mut self) {
        let scaled = self.natural.map(|v| v * self.scale());
        let limit = |extent: Pixels, room: Pixels| ((extent - room) * 0.5).max(px(0.));
        let x = limit(scaled.width, self.area.size.width);
        let y = limit(scaled.height, self.area.size.height);
        self.offset.x = self.offset.x.clamp(-x, x);
        self.offset.y = self.offset.y.clamp(-y, y);
    }

    fn frame(&self) -> Bounds<Pixels> {
        Bounds::centered_at(
            self.area.center() + self.offset,
            self.natural.map(|v| v * self.scale()),
        )
    }

    fn change(&mut self, zoom: Zoom, mouse: Option<Point<Pixels>>) {
        if self.natural.width == px(0.) {
            return;
        }
        let start = self.scale();
        self.drag = None;
        self.zoom = match zoom {
            Zoom::Fit => None,
            Zoom::Actual => Some(1.),
            Zoom::By(factor) => Some((start * factor).clamp(0.01, 16.)),
        };
        // Keep the point under the cursor still, including at fractional scales.
        let origin = mouse.unwrap_or(self.area.center()) - self.area.center();
        self.offset = origin + (self.offset - origin) * (self.scale() / start);
        self.clamp();
    }
}

impl ImageTab {
    pub fn format(&self) -> &'static str {
        match &self.state {
            Load::Ready(image) => image.format,
            _ => "Image",
        }
    }

    pub fn release(&mut self, window: &mut Window) {
        if matches!(self.state, Load::Failed(_)) {
            return;
        }
        if let Load::Ready(image) = std::mem::take(&mut self.state) {
            let _ = window.drop_image(image.pixels);
        }
    }

    pub fn prepare(&mut self, root: &Path, path: &Path, cx: &mut Context<ForgeShell>) {
        if !matches!(self.state, Load::Idle) {
            return;
        }
        let token = Arc::new(());
        let pending = Arc::downgrade(&token);
        self.state = Load::Pending(token);
        let root = root.to_owned();
        let path = path.to_owned();
        cx.spawn(async move |this, cx| {
            let request = pending.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let data = editor::read_bytes(&root, &path).map_err(|e| e.to_string())?;
                    if request.upgrade().is_none() {
                        return Err("Closed".into());
                    }
                    Picture::decode(data)
                })
                .await;
            let Some(token) = pending.upgrade() else {
                return;
            };
            let _ = this.update(cx, |shell, cx| {
                // A reload, close or workspace switch invalidates the token,
                // even when the new tab has exactly the same path.
                for tab in &mut shell.workspace.tabs {
                    if let Surface::Image(image) = &mut tab.surface
                        && let Load::Pending(id) = &image.state
                        && Arc::ptr_eq(id, &token)
                    {
                        image.state = match result {
                            Ok(picture) => Load::Ready(picture),
                            Err(error) => Load::Failed(error),
                        };
                        cx.notify();
                        break;
                    }
                }
            });
        })
        .detach();
    }

    pub fn zoom(&self, side: Pane, zoom: Zoom) {
        let view = &self.views[side as usize];
        let mut v = view.get();
        v.change(zoom, None);
        view.set(v);
    }

    pub fn render(&self, u: &Ui, side: Pane, width: f32, cx: &mut Context<ForgeShell>) -> Div {
        let image = match &self.state {
            Load::Ready(picture) => picture,
            Load::Failed(error) => return unavailable(u, "Unable to open image", error, side, cx),
            _ => {
                return col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(u.p(10.))
                    .child(u.icon("image", 32.))
                    .child(u.sub("Opening image…"));
            }
        };
        let view = &self.views[side as usize];
        let zoom = view.get().zoom;
        let mut toolbar = row()
            .flex_none()
            .w_full()
            .h(u.p(43.))
            .px(u.p(12.))
            .gap(u.p(4.))
            .border_t_1()
            .border_color(u.hairline())
            .bg(u.bg_surface)
            .child(u.sub(image.dimensions()))
            .when(width > 410., |d| {
                d.child(u.sub(format!("  ·   {}", image.file_size())))
            })
            .child(space());
        for (name, icon, change, title) in [
            ("out", "minus", Zoom::By(0.8), "Zoom out  ·  Ctrl −"),
            ("fit", "", Zoom::Fit, "Fit image  ·  Ctrl 0"),
            ("in", "plus", Zoom::By(1.25), "Zoom in  ·  Ctrl +"),
            ("actual", "", Zoom::Actual, "Actual size"),
        ] {
            let view = view.clone();
            let active = matches!(change, Zoom::Actual) && zoom == Some(1.);
            toolbar = toolbar.child(
                u.choice(
                    format!("image-{side:?}-{name}"),
                    active.then(|| u.select()),
                    cx,
                    move |_, _| {
                        let mut v = view.get();
                        v.change(change, None);
                        view.set(v);
                    },
                )
                .flex_none()
                .justify_center()
                .h(u.p(28.))
                .aria_label(title)
                .tooltip(u.hint(title))
                .w(u.p(if name == "fit" {
                    58.
                } else if name == "actual" {
                    39.
                } else {
                    28.
                }))
                .when(!icon.is_empty(), |d| d.child(u.icon(icon, 16.)))
                .when(name == "fit", |d| {
                    d.bg(u.hover()).child(
                        u.text(
                            zoom.map(|z| format!("{:.0}%", 100. * z))
                                .unwrap_or_else(|| "Fit".into()),
                        ),
                    )
                })
                .when(name == "actual", |d| {
                    d.child(u.label(
                        "1:1",
                        12.5,
                        if active { u.active() } else { u.text_secondary },
                    ))
                }),
            );
        }
        let pixels = image.pixels.clone();
        let natural = size(px(image.width as f32), px(image.height as f32));
        let clear = image.transparent;
        let checker = [u.color(0x444442, 0xf9f9f7), u.color(0x373735, 0xe5e5e2)];
        let painted = view.clone();
        let line = u.hairline();
        let artwork = canvas(
            move |bounds, window, _| {
                let mut v = painted.get();
                v.area = bounds;
                v.natural = natural / window.scale_factor();
                v.clamp();
                painted.set(v);
                v.frame()
            },
            move |bounds, frame, window, _| {
                let visible = bounds.intersect(&frame);
                window.paint_quad(fill(visible.dilate(px(1.)), line));
                if clear {
                    window.paint_quad(fill(visible, checker[0]));
                    let step = px(12.);
                    let mut y = visible.top();
                    let mut odd = false;
                    while y < visible.bottom() {
                        let mut x = visible.left() + if odd { step } else { px(0.) };
                        while x < visible.right() {
                            let cell = Bounds::new(point(x, y), size(step, step));
                            window.paint_quad(fill(cell.intersect(&visible), checker[1]));
                            x += step * 2.;
                        }
                        y += step;
                        odd = !odd;
                    }
                }
                if let Err(error) =
                    window.paint_image(bounds, frame, Default::default(), pixels, 0, false)
                {
                    tracing::warn!(%error,"Could not paint image");
                }
            },
        )
        .size_full();
        let down = view.clone();
        let moved = view.clone();
        let wheel = view.clone();
        let up = view.clone();
        let out = view.clone();
        let area = col()
            .flex_1()
            .w_full()
            .overflow_hidden()
            .bg(u.bg_canvas)
            .cursor(if view.get().drag.is_some() {
                gpui::CursorStyle::ClosedHand
            } else {
                gpui::CursorStyle::OpenHand
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, e: &gpui::MouseDownEvent, _, cx| {
                    let mut v = down.get();
                    if e.click_count == 2 {
                        v.change(
                            if v.zoom.is_none() {
                                Zoom::Actual
                            } else {
                                Zoom::Fit
                            },
                            Some(e.position),
                        );
                    } else {
                        v.drag = Some(e.position);
                    }
                    down.set(v);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |_, e: &gpui::MouseMoveEvent, _, cx| {
                let mut v = moved.get();
                if let Some(last) = v.drag {
                    v.drag = e.dragging().then_some(e.position);
                    v.offset += e.position - last;
                    v.clamp();
                    moved.set(v);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| end_pan(&up, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| end_pan(&out, cx)),
            )
            .on_scroll(cx.listener(move |_, e: &gpui::ScrollEvent, _, cx| {
                let mut v = wheel.get();
                let delta = e.delta.pixel_delta(px(32.));
                if e.modifiers.control || e.modifiers.platform {
                    let factor = (f32::from(delta.y) / 150.).clamp(-1., 1.).exp();
                    v.change(Zoom::By(factor), Some(e.position));
                } else {
                    v.offset += delta;
                    v.clamp();
                }
                wheel.set(v);
                cx.notify();
                cx.stop_propagation();
            }))
            .child(artwork);
        col().flex_1().w_full().child(area).child(toolbar)
    }
}

fn end_pan(view: &Cell<Viewport>, cx: &mut Context<ForgeShell>) {
    let mut v = view.get();
    if v.drag.take().is_some() {
        view.set(v);
        cx.notify();
    }
}

pub(super) fn unavailable(
    u: &Ui,
    title: &str,
    reason: &str,
    side: Pane,
    cx: &mut Context<ForgeShell>,
) -> Div {
    col()
        .flex_1()
        .w_full()
        .items_center()
        .justify_center()
        .p(u.p(20.))
        .gap(u.p(12.))
        .child(u.icon("warning", 32.))
        .child(u.title(title.to_owned()))
        .child(
            div()
                .max_w(u.p(320.))
                .text_center()
                .text_size(u.p(13.))
                .text_color(u.text_secondary)
                .child(reason.to_owned()),
        )
        .child(
            row()
                .id(format!("retry-{side:?}"))
                .cursor_pointer()
                .rounded(u.p(8.))
                .on_click(cx.listener(|s, _, window, cx| s.reload_file(window, cx)))
                .hover(|d| d.bg(u.hover()))
                .h(u.p(32.))
                .px(u.p(12.))
                .gap(u.p(7.))
                .bg(u.bg_surface)
                .child(u.icon("refresh", 16.))
                .child(u.text("Reload")),
        )
}

impl ImageTab {
    pub fn inspector(
        &self,
        u: &Ui,
        width: f32,
        tab: &editor::Tab,
        expanded: bool,
        cx: &mut Context<ForgeShell>,
    ) -> Div {
        use gpui::{ObjectFit, StyledImage};
        let mut panel = col().flex_none().w(u.p(width)).pb(u.p(20.)).gap(u.p(14.));
        let name = tab.name();
        let parent = tab.path.parent().unwrap_or(Path::new("")).to_owned();
        let info = row()
            .gap(u.p(12.))
            .flex_none()
            .pb(u.p(4.))
            .child(u.document(&tab.path, 44.))
            .child(
                col()
                    .flex_1()
                    .gap(u.p(3.))
                    .child(u.title(name))
                    .child(u.sub(format!("{}   ·   Read only", self.format()))),
            )
            .child(
                u.button("reveal-image", "folder", cx, move |s, cx| {
                    s.browse(parent.clone(), cx)
                })
                .aria_label("Show containing folder")
                .tooltip(u.hint("Show containing folder")),
            );
        let Load::Ready(image) = &self.state else {
            return panel.child(info);
        };
        if expanded {
            panel =
                panel.child(
                    img(image.pixels.clone())
                        .w_full()
                        .h(u.p(
                            (width * image.height as f32 / image.width as f32).min(u.height * 0.49)
                        ))
                        .object_fit(ObjectFit::Contain),
                );
        }
        let mut rows = col().gap(u.p(13.)).flex_none().py(u.p(6.));
        let ratio = gcd(image.width, image.height);
        let aspect = format!("{} : {}", image.width / ratio, image.height / ratio);
        for (label, value) in [
            ("Dimensions", image.dimensions()),
            ("File size", image.file_size()),
            ("Aspect ratio", aspect),
            (
                "Transparency",
                if image.transparent { "Yes" } else { "No" }.to_owned(),
            ),
        ] {
            rows = rows.child(
                row()
                    .gap(u.p(8.))
                    .child(u.sub(label))
                    .child(space())
                    .child(u.text(value).font_weight(FontWeight::MEDIUM)),
            );
        }
        panel = panel.child(info).child(u.line()).child(rows);
        if !image.colors.is_empty() {
            let mut colors = row().flex_none().gap(u.p(6.));
            for (i, &color) in image.colors.iter().enumerate() {
                let hex = format!("#{color:06X}");
                let label = format!("Copy {hex}");
                colors = colors.child(
                    u.hit(format!("swatch-{i}"), cx, move |s, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(hex.clone()));
                        let index = s.workspace.current_index();
                        if let Some(tab) = s.workspace.tabs.get_mut(index)
                            && let Surface::Image(image) = &mut tab.surface
                        {
                            image.copied = Some(color);
                        }
                    })
                    .flex_1()
                    .h(u.p(43.))
                    .aria_label(label.clone())
                    .tooltip(u.hint(label))
                    .child(
                        row()
                            .size_full()
                            .justify_center()
                            .rounded(u.p(7.))
                            .border_1()
                            .border_color(u.hairline())
                            .bg(rgb(color))
                            .when(self.copied == Some(color), |d| {
                                d.child(
                                    row()
                                        .size(u.p(19.))
                                        .rounded_full()
                                        .justify_center()
                                        .bg(u.bg_canvas)
                                        .child(u.mark("check", 14., u.text_primary)),
                                )
                            }),
                    ),
                );
            }
            panel = panel
                .child(u.line())
                .child(
                    row()
                        .mt(u.p(5.))
                        .gap(u.p(6.))
                        .child(u.text("Palette").font_weight(FontWeight::SEMIBOLD))
                        .child(space())
                        .child(
                            u.sub(
                                self.copied
                                    .map(|c| format!("Copied #{c:06X}"))
                                    .unwrap_or_else(|| "Click to copy".into()),
                            ),
                        ),
                )
                .child(colors);
        }
        panel
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_sierra_and_handles_invalid_images() {
        let bytes = include_bytes!("../../../../examples/Sierra/assets/alpine.webp");
        let picture = Picture::decode(bytes.to_vec()).unwrap();
        assert_eq!(picture.format, "WebP");
        assert_eq!((picture.width, picture.height), (1200, 830));
        assert_eq!(picture.bytes, bytes.len());
        assert_eq!(picture.colors.len(), 5);
        assert!(Picture::decode(b"not a picture".to_vec()).is_err());
        assert!(Picture::decode(bytes[..48].to_vec()).is_err());
    }

    #[test]
    fn transparent_pixels_do_not_pollute_swatches_and_bgra_matches_gpui() {
        let mut pixels = image::RgbaImage::new(2, 1);
        pixels.put_pixel(0, 0, image::Rgba([230, 17, 35, 255]));
        pixels.put_pixel(1, 0, image::Rgba([0, 200, 255, 0]));
        let mut bytes = Cursor::new(vec![]);
        pixels.write_to(&mut bytes, ImageFormat::Png).unwrap();
        let image = Picture::decode(bytes.into_inner()).unwrap();
        assert_eq!(&image.pixels.as_bytes(0).unwrap()[..4], &[35, 17, 230, 255]);
        assert_eq!(image.colors, vec![0xe61123]);
        assert!(image.transparent);
    }

    #[test]
    fn fitted_image_stays_centered_and_zoom_keeps_cursor_target() {
        let mut view = Viewport {
            area: Bounds::new(point(px(0.), px(0.)), size(px(644.), px(444.))),
            natural: size(px(1200.), px(800.)),
            ..Default::default()
        };
        assert_eq!(view.scale(), 0.5);
        let anchor = point(px(400.), px(260.));
        let before = anchor - view.frame().origin;
        view.change(Zoom::By(2.), Some(anchor));
        assert_eq!(view.scale(), 1.);
        assert_eq!(anchor - view.frame().origin, before * 2.);
        view.offset = point(px(999.), px(-999.));
        view.clamp();
        assert_eq!(view.frame().left(), px(0.));
        assert_eq!(view.frame().bottom(), view.area.bottom());
        view.change(Zoom::Fit, None);
        assert_eq!(view.frame().center(), view.area.center());
        view.change(Zoom::By(500.), None);
        assert_eq!(view.scale(), 16.);
    }
}
