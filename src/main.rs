#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod sensors;
mod stats;

use std::collections::VecDeque;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Galley, Painter, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, pos2, vec2,
};

use sensors::{Battery, Level, PowerState, Sample};

const BG_TOP: Color32 = Color32::from_rgb(20, 15, 29);
const BG_TOP_RIGHT: Color32 = Color32::from_rgb(31, 19, 39);
const BG_BOTTOM: Color32 = Color32::from_rgb(24, 16, 31);
const BG_BOTTOM_RIGHT: Color32 = Color32::from_rgb(42, 23, 48);
const CARD: Color32 = Color32::from_rgb(34, 26, 46);
const CARD_BORDER: Color32 = Color32::from_rgb(74, 49, 86);
const TRACK: Color32 = Color32::from_rgb(49, 36, 64);
const TEXT_DIM: Color32 = Color32::from_rgb(201, 169, 196);
const TEXT_MUTED: Color32 = Color32::from_rgb(138, 111, 141);
const PINK: Color32 = Color32::from_rgb(255, 126, 182);
const GREEN: Color32 = Color32::from_rgb(126, 232, 200);
const AMBER: Color32 = Color32::from_rgb(255, 217, 125);
const RED: Color32 = Color32::from_rgb(255, 107, 142);
const LAVENDER: Color32 = Color32::from_rgb(183, 148, 246);

const HISTORY_LEN: usize = 60;
const BOLD_NAME: &str = "mplus_bold";

static BOLD_FAMILY: LazyLock<FontFamily> = LazyLock::new(|| FontFamily::Name(BOLD_NAME.into()));

fn bold(size: f32) -> FontId {
    FontId::new(size, BOLD_FAMILY.clone())
}

#[derive(Clone, Copy, PartialEq)]
enum SensorStatus {
    Active,
    Starting,
    Inactive,
}

struct App {
    session_start: Instant,
    battery: Battery,
    sample: Sample,
    last_ok: Option<Instant>,
    cpu_hist: VecDeque<f32>,
    gpu_hist: VecDeque<f32>,
    status: SensorStatus,
    launch: Option<Instant>,
    launch_error: Option<String>,
    last_poll: Instant,
    last_battery: Instant,
    last_heartbeat: Instant,
    ruka: egui::TextureHandle,
}

impl App {
    fn new(ruka: egui::TextureHandle) -> Self {
        let now = Instant::now();
        let mut app = Self {
            session_start: now,
            battery: Battery::unknown(),
            sample: Sample::default(),
            last_ok: None,
            cpu_hist: VecDeque::with_capacity(HISTORY_LEN),
            gpu_hist: VecDeque::with_capacity(HISTORY_LEN),
            status: SensorStatus::Inactive,
            launch: None,
            launch_error: None,
            last_poll: now - Duration::from_secs(1),
            last_battery: now - Duration::from_secs(1),
            last_heartbeat: now - Duration::from_secs(1),
            ruka,
        };
        app.startup();
        app
    }

    fn startup(&mut self) {
        #[cfg(windows)]
        {
            // Helper may already be running from an earlier launch.
            if let Some(sample) = sensors::read_sample(&bridge::sensors_path()) {
                if sample.is_fresh(sensors::now_ms()) && sample.error.is_none() {
                    self.apply_sample(sample);
                    self.status = SensorStatus::Active;
                    bridge::touch_heartbeat();
                    return;
                }
            }
            bridge::touch_heartbeat();
            self.launch_helper();
        }
        #[cfg(not(windows))]
        {
            self.battery = sensors::battery();
            let sample = sensors::linux_sample();
            self.apply_sample(sample);
            self.status = SensorStatus::Active;
        }
    }

    fn launch_helper(&mut self) {
        self.launch = Some(Instant::now());
        self.launch_error = None;
        self.sample.error = None;
        bridge::touch_heartbeat();
        self.last_heartbeat = Instant::now();
        match bridge::spawn_helper() {
            Ok(()) => self.status = SensorStatus::Starting,
            Err(err) => {
                self.launch_error = Some(err);
                self.status = SensorStatus::Inactive;
            }
        }
    }

    fn apply_sample(&mut self, sample: Sample) {
        if sample.error.is_none() {
            if let Some(t) = sample.cpu_temp {
                push_hist(&mut self.cpu_hist, t);
            }
            if let Some(t) = sample.gpu_temp {
                push_hist(&mut self.gpu_hist, t);
            }
            self.last_ok = Some(Instant::now());
        }
        self.sample = sample;
    }

    fn tick(&mut self, now: Instant) {
        #[cfg(windows)]
        {
            if now.duration_since(self.last_poll) >= Duration::from_millis(300) {
                self.last_poll = now;
                if let Some(sample) = sensors::read_sample(&bridge::sensors_path()) {
                    if sample.ts != self.sample.ts {
                        self.apply_sample(sample);
                    }
                }
            }
            if now.duration_since(self.last_heartbeat) >= Duration::from_secs(1) {
                self.last_heartbeat = now;
                bridge::touch_heartbeat();
            }
        }

        #[cfg(not(windows))]
        {
            if now.duration_since(self.last_poll) >= Duration::from_secs(1) {
                self.last_poll = now;
                let sample = sensors::linux_sample();
                self.apply_sample(sample);
            }
        }

        if now.duration_since(self.last_battery) >= Duration::from_secs(1) {
            self.last_battery = now;
            self.battery = sensors::battery();
        }

        let fresh = self
            .last_ok
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(2500));
        if fresh {
            self.status = SensorStatus::Active;
        } else if let Some(launch) = self.launch {
            if now.duration_since(launch) < Duration::from_secs(12) {
                self.status = SensorStatus::Starting;
            } else {
                self.status = SensorStatus::Inactive;
                if self.launch_error.is_none() && self.sample.error.is_none() {
                    self.launch_error =
                        Some("Sensor tidak merespons. Klik untuk mencoba lagi.".into());
                }
            }
        } else {
            self.status = SensorStatus::Inactive;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        self.tick(now);
        ui.ctx().request_repaint_after(Duration::from_millis(80));

        let session_secs = now.duration_since(self.session_start).as_secs();
        let elapsed = now.duration_since(self.session_start).as_secs_f32();

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG_TOP))
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let painter = ui.painter_at(rect);
                paint_background(&painter, rect);
                paint_petals(&painter, rect, elapsed);

                let inner = rect.shrink(22.0);

                let gap = 14.0;
                let sidebar_w = (inner.width() * 0.27).clamp(136.0, 170.0);
                let left_w = (inner.width() - sidebar_w - gap).max(200.0);
                let area = Rect::from_min_max(
                    pos2(inner.min.x, inner.min.y),
                    pos2(inner.min.x + left_w, inner.max.y),
                );
                let sidebar =
                    Rect::from_min_max(pos2(inner.max.x - sidebar_w, inner.min.y), inner.max);

                let cw = ((area.width() - gap) * 0.5).max(120.0);
                let ch = ((area.height() - gap) * 0.5).max(110.0);
                let card = |col: usize, row: usize| {
                    Rect::from_min_size(
                        pos2(
                            area.min.x + col as f32 * (cw + gap),
                            area.min.y + row as f32 * (ch + gap),
                        ),
                        vec2(cw, ch),
                    )
                };

                paint_temp_card(
                    &painter,
                    card(0, 0),
                    "CPU",
                    self.sample.cpu_name.as_deref(),
                    self.sample.cpu_temp,
                    &self.cpu_hist,
                );
                paint_temp_card(
                    &painter,
                    card(1, 0),
                    "GPU",
                    self.sample.gpu_name.as_deref(),
                    self.sample.gpu_temp,
                    &self.gpu_hist,
                );
                paint_battery_card(&painter, card(0, 1), &self.battery);
                paint_playtime_card(&painter, card(1, 1), session_secs);
                self.paint_ruka(ui, &painter, sidebar, elapsed);
            });
    }
}

impl App {
    fn paint_ruka(&mut self, ui: &mut egui::Ui, painter: &Painter, sidebar: Rect, elapsed: f32) {
        if self.status == SensorStatus::Inactive {
            let resp = ui.interact(sidebar, ui.scope_id().with("ruka_retry"), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.launch_helper();
            }
        }

        let aspect = 225.0 / 350.0;
        let ruka_h = sidebar.height().min(sidebar.width() / aspect);
        let ruka_w = ruka_h * aspect;
        let breath = (elapsed * 1.7).sin() * 2.0;
        let ruka_rect = Rect::from_min_size(
            pos2(
                sidebar.center().x - ruka_w * 0.5,
                sidebar.max.y - ruka_h + breath,
            ),
            vec2(ruka_w, ruka_h),
        );

        painter.circle_filled(
            pos2(sidebar.center().x, ruka_rect.center().y),
            ruka_w * 0.72,
            Color32::from_rgba_unmultiplied(255, 126, 182, 12),
        );
        painter.image(
            self.ruka.id(),
            ruka_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );

        // --- Digital clock above Ruka ---
        let clock_h = 36.0;
        let clock_y = sidebar.min.y.max(ruka_rect.min.y - clock_h - 10.0);
        let clock_x = sidebar.center().x - ruka_w * 0.5;
        let clock_w = ruka_w;
        let clock_rect = Rect::from_min_size(pos2(clock_x, clock_y), vec2(clock_w, clock_h));

        // Semi-transparent background for contrast
        painter.rect_filled(
            clock_rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(30, 20, 40, 180),
        );
        painter.rect_stroke(
            clock_rect,
            CornerRadius::same(6),
            Stroke::new(1.0, Color32::from_rgb(100, 70, 130)),
            StrokeKind::Inside,
        );

        // Get current WIB time (Jakarta, UTC+7)
        let now = std::time::SystemTime::now();
        let since_epoch = now.duration_since(std::time::UNIX_EPOCH).unwrap();
        let secs_since_epoch = since_epoch.as_secs();
        // Jakarta (WIB) is UTC+7
        let secs = (secs_since_epoch + 7 * 3600) % 86400; // within one day, +7h offset
        let hour = (secs / 3600) % 24;
        let minute = (secs % 3600) / 60;
        let time_str = format!("{:02}:{:02}", hour, minute);

        // Center the time text
        let font = FontId::proportional(24.0);
        let galley = painter.layout_no_wrap(time_str.clone(), font, Color32::WHITE);
        let text_x = clock_rect.center().x - galley.size().x * 0.5;
        let text_y = clock_rect.center().y - galley.size().y * 0.5 + 1.0;
        painter.galley(pos2(text_x, text_y), galley, Color32::WHITE);
    }
}

fn paint_background(painter: &Painter, rect: Rect) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), BG_TOP);
    mesh.colored_vertex(rect.right_top(), BG_TOP_RIGHT);
    mesh.colored_vertex(rect.left_bottom(), BG_BOTTOM);
    mesh.colored_vertex(rect.right_bottom(), BG_BOTTOM_RIGHT);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(Shape::mesh(mesh));
}

fn paint_petals(painter: &Painter, rect: Rect, t: f32) {
    let seeds = [
        0.13, 0.29, 0.47, 0.61, 0.73, 0.86, 0.07, 0.38, 0.55, 0.68, 0.91, 0.22,
    ];
    for (i, s) in seeds.iter().enumerate() {
        let fi = i as f32;
        let speed = 0.012 + 0.010 * (fi * 0.618).fract();
        let p = (*s + t * speed).fract();
        let y = rect.min.y + p * rect.height();
        let base_x = (fi * 0.618 + *s).fract();
        let x = rect.min.x + base_x * rect.width() + (t * 0.45 + fi * 1.7).sin() * 12.0;
        let size = 2.6 + 2.2 * (fi * 0.37).fract();
        let rot = t * 0.35 + fi * 1.3;
        let alpha = (26.0 + 26.0 * (fi * 0.53).fract()) as u8;
        let color = Color32::from_rgba_unmultiplied(255, 150, 195, alpha);
        let mut pts = Vec::with_capacity(8);
        for k in 0..8 {
            let a = k as f32 / 8.0 * std::f32::consts::TAU;
            let ex = a.cos() * size * 1.25;
            let ey = a.sin() * size * 0.62;
            let (s_r, c_r) = rot.sin_cos();
            pts.push(pos2(x + ex * c_r - ey * s_r, y + ex * s_r + ey * c_r));
        }
        painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

fn push_hist(hist: &mut VecDeque<f32>, value: f32) {
    if hist.len() == HISTORY_LEN {
        hist.pop_front();
    }
    hist.push_back(value);
}

fn level_color(level: Level) -> Color32 {
    match level {
        Level::Green => GREEN,
        Level::Amber => AMBER,
        Level::Red => RED,
        Level::Muted => TEXT_MUTED,
    }
}

fn temp_mood(level: Level) -> &'static str {
    match level {
        Level::Green => "Zzz",
        Level::Amber => "Hmm",
        Level::Red => "Grr",
        Level::Muted => "",
    }
}

/// Drops suffixes like " with Radeon Graphics" / " CPU @ 2.60GHz" and brand noise
/// that the card headers don't have room for.
fn short_device_name(name: &str) -> String {
    let head = name.split(" with ").next().unwrap_or(name);
    let head = head.split(" CPU @ ").next().unwrap_or(head);
    let cleaned = head.replace("(R)", "").replace("(TM)", "");
    let trimmed = cleaned.trim();
    trimmed
        .strip_prefix("AMD ")
        .unwrap_or(trimmed)
        .trim()
        .to_owned()
}

fn fit_text(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Option<Arc<Galley>> {
    if max_width <= 12.0 || text.is_empty() {
        return None;
    }
    let mut chars: Vec<char> = text.chars().collect();
    loop {
        let galley = painter.layout_no_wrap(chars.iter().collect(), font.clone(), color);
        if galley.size().x <= max_width {
            return Some(galley);
        }
        if chars.len() <= 4 {
            return None;
        }
        chars.pop();
        if let Some(last) = chars.last_mut() {
            *last = '…';
        }
    }
}

fn paint_card(painter: &Painter, rect: Rect) -> Rect {
    painter.rect_filled(rect, CornerRadius::same(18), CARD);
    painter.rect_stroke(
        rect,
        CornerRadius::same(18),
        Stroke::new(1.0, CARD_BORDER),
        StrokeKind::Inside,
    );
    rect.shrink(17.0)
}

/// Paints the title on the left and an optional dim device name on the right.
fn paint_card_header(painter: &Painter, inner: Rect, label: &str, right: Option<&str>) {
    let label_galley = painter.layout_no_wrap(label.to_owned(), bold(13.0), PINK);
    let label_w = label_galley.size().x;
    painter.galley(inner.left_top(), label_galley, PINK);
    if let Some(right) = right {
        let max_w = inner.width() - label_w - 8.0;
        if let Some(galley) = fit_text(painter, right, FontId::proportional(9.5), TEXT_MUTED, max_w)
        {
            let pos = pos2(inner.max.x - galley.size().x, inner.min.y + 3.0);
            painter.galley(pos, galley, TEXT_MUTED);
        }
    }
}

/// Paints a big number with a smaller unit to its right, shrinking to fit `max_width`.
/// Returns the right edge and height of the big number.
fn paint_big_value(
    painter: &Painter,
    origin: Pos2,
    number: &str,
    unit: &str,
    number_size: f32,
    unit_size: f32,
    color: Color32,
    unit_color: Color32,
    max_width: f32,
) -> (f32, f32) {
    let unit_galley = if unit.is_empty() {
        None
    } else {
        Some(painter.layout_no_wrap(unit.to_owned(), bold(unit_size), unit_color))
    };
    let unit_w = unit_galley
        .as_ref()
        .map(|g| g.size().x + 4.0)
        .unwrap_or(0.0);
    let mut size = number_size;
    let mut galley = painter.layout_no_wrap(number.to_owned(), bold(size), color);
    while galley.size().x + unit_w > max_width && size > 20.0 {
        size -= 2.0;
        galley = painter.layout_no_wrap(number.to_owned(), bold(size), color);
    }
    let num_w = galley.size().x;
    let num_h = galley.size().y;
    painter.galley(origin, galley, color);
    if let Some(unit_galley) = unit_galley {
        let pos = pos2(
            origin.x + num_w + 3.0,
            origin.y + num_h - unit_galley.size().y - size * 0.12,
        );
        painter.galley(pos, unit_galley, unit_color);
    }
    (origin.x + num_w + unit_w, num_h)
}

fn paint_temp_card(
    painter: &Painter,
    rect: Rect,
    label: &str,
    device_name: Option<&str>,
    temp: Option<f32>,
    history: &VecDeque<f32>,
) {
    let inner = paint_card(painter, rect);
    let short_name = device_name.map(short_device_name);
    paint_card_header(painter, inner, label, short_name.as_deref());

    let spark = Rect::from_min_max(pos2(inner.min.x, inner.max.y - 28.0), inner.max);
    match temp {
        Some(t) => {
            let level = sensors::temp_level(t);
            let color = level_color(level);
            let origin = pos2(inner.min.x, inner.min.y + 31.0);
            let (end_x, num_h) = paint_big_value(
                painter,
                origin,
                &format!("{t:.0}"),
                "°C",
                46.0,
                17.0,
                color,
                TEXT_DIM,
                inner.width(),
            );

            let mood = temp_mood(level);
            if !mood.is_empty() {
                let chip_galley = painter.layout_no_wrap(mood.to_owned(), bold(11.0), color);
                let chip_w = chip_galley.size().x + 14.0;
                let chip_h = chip_galley.size().y + 6.0;
                let chip_x = end_x + 8.0;
                if chip_x + chip_w <= inner.max.x {
                    let chip = Rect::from_min_size(
                        pos2(chip_x, origin.y + (num_h - chip_h) * 0.5),
                        vec2(chip_w, chip_h),
                    );
                    painter.rect_filled(
                        chip,
                        CornerRadius::same((chip_h * 0.5) as u8),
                        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28),
                    );
                    painter.galley(
                        pos2(
                            chip.center().x - chip_galley.size().x * 0.5,
                            chip.center().y - chip_galley.size().y * 0.5,
                        ),
                        chip_galley,
                        color,
                    );
                }
            }
            paint_sparkline(painter, spark, history, color);
        }
        None => {
            painter.text(
                pos2(inner.min.x, inner.min.y + 38.0),
                Align2::LEFT_TOP,
                "—",
                bold(42.0),
                TEXT_MUTED,
            );
            paint_sparkline(painter, spark, &VecDeque::new(), TEXT_MUTED);
        }
    }
}

fn paint_sparkline(painter: &Painter, area: Rect, values: &VecDeque<f32>, color: Color32) {
    if values.len() < 2 {
        painter.line_segment(
            [pos2(area.min.x, area.max.y), pos2(area.max.x, area.max.y)],
            Stroke::new(1.0, TRACK),
        );
        return;
    }
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for &v in values {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if hi - lo < 10.0 {
        let mid = (hi + lo) * 0.5;
        lo = mid - 5.0;
        hi = mid + 5.0;
    }
    let n = values.len();
    let span = (n - 1) as f32;
    let mut points: Vec<Pos2> = Vec::with_capacity(n);
    for (i, &v) in values.iter().enumerate() {
        let x = area.min.x + area.width() * (i as f32 / span);
        let y = area.max.y - (v - lo) / (hi - lo) * area.height();
        points.push(pos2(x, y));
    }
    painter.line_segment(
        [pos2(area.min.x, area.max.y), pos2(area.max.x, area.max.y)],
        Stroke::new(1.0, TRACK),
    );
    painter.add(Shape::line(points, Stroke::new(2.0, color)));
}

fn paint_battery_card(painter: &Painter, rect: Rect, battery: &Battery) {
    let inner = paint_card(painter, rect);
    paint_card_header(painter, inner, "バッテリー", None);

    let color = level_color(sensors::battery_level(battery.percent));
    match battery.percent {
        Some(percent) => {
            paint_big_value(
                painter,
                pos2(inner.min.x, inner.min.y + 31.0),
                &format!("{percent}"),
                "%",
                46.0,
                18.0,
                color,
                TEXT_DIM,
                inner.width(),
            );
        }
        None => {
            painter.text(
                pos2(inner.min.x, inner.min.y + 38.0),
                Align2::LEFT_TOP,
                "—",
                bold(42.0),
                TEXT_MUTED,
            );
        }
    }

    let sub_color = if battery.state == PowerState::Charging || battery.state == PowerState::Full {
        GREEN
    } else {
        TEXT_DIM
    };
    painter.text(
        pos2(inner.min.x, inner.max.y - 37.0),
        Align2::LEFT_TOP,
        battery.label(),
        FontId::proportional(12.5),
        sub_color,
    );
    let bar = Rect::from_min_max(pos2(inner.min.x, inner.max.y - 14.0), inner.max);
    paint_battery_bar(painter, bar, battery.percent, color);
}

fn paint_battery_bar(painter: &Painter, area: Rect, percent: Option<u8>, color: Color32) {
    let body_w = (area.width() - 6.0).max(10.0);
    let body = Rect::from_min_size(pos2(area.min.x, area.max.y - 14.0), vec2(body_w, 14.0));
    painter.rect_stroke(
        body,
        CornerRadius::same(5),
        Stroke::new(1.3, TEXT_MUTED),
        StrokeKind::Inside,
    );
    let nub = Rect::from_min_size(
        pos2(body.max.x + 2.0, body.center().y - 3.5),
        vec2(3.0, 7.0),
    );
    painter.rect_filled(nub, CornerRadius::same(1), TEXT_MUTED);
    if let Some(percent) = percent {
        let frac = (percent as f32 / 100.0).clamp(0.0, 1.0);
        let track = body.shrink(3.0);
        let w = (track.width() * frac).max(if frac > 0.0 { 4.0 } else { 0.0 });
        if w > 0.0 {
            let fill = Rect::from_min_size(track.min, vec2(w, track.height()));
            painter.rect_filled(fill, CornerRadius::same(2), color);
        }
    }
}

fn paint_playtime_card(painter: &Painter, rect: Rect, session_secs: u64) {
    let inner = paint_card(painter, rect);
    paint_card_header(painter, inner, "プレイ", Some("Reza"));

    let timer = stats::format_session(session_secs);
    let mut size = 38.0;
    let mut galley = painter.layout_no_wrap(timer.clone(), bold(size), LAVENDER);
    if galley.size().x > inner.width() {
        size = (size * inner.width() / galley.size().x).max(16.0);
        galley = painter.layout_no_wrap(timer, bold(size), LAVENDER);
    }
    let body = Rect::from_min_max(pos2(inner.min.x, inner.min.y + 24.0), inner.max);
    let pos = pos2(
        body.center().x - galley.size().x * 0.5,
        body.center().y - galley.size().y * 0.5,
    );
    painter.galley(pos, galley, LAVENDER);
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "mplus".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/mplus_rounded.ttf"
        ))),
    );
    fonts.font_data.insert(
        BOLD_NAME.to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../assets/mplus_rounded_bold.ttf"
        ))),
    );

    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "mplus".to_owned());

    let mut bold_chain = vec![BOLD_NAME.to_owned()];
    if let Some(prop) = fonts.families.get(&FontFamily::Proportional) {
        bold_chain.extend(prop.iter().cloned());
    }
    fonts
        .families
        .insert(FontFamily::Name(BOLD_NAME.into()), bold_chain);
    ctx.set_fonts(fonts);
}

fn load_ruka(ctx: &egui::Context) -> egui::TextureHandle {
    let img = image::load_from_memory(include_bytes!("../assets/ruka.png"))
        .expect("assets/ruka.png harus bisa dibaca")
        .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    ctx.load_texture("ruka", color, egui::TextureOptions::LINEAR)
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([660.0, 440.0])
            .with_min_inner_size([560.0, 420.0])
            .with_title("Performance Tracker"),
        ..Default::default()
    };
    eframe::run_native(
        "Performance Tracker",
        options,
        Box::new(|cc| {
            install_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let ruka = load_ruka(&cc.egui_ctx);
            Ok(Box::new(App::new(ruka)))
        }),
    )
}
