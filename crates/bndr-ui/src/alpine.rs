//! Phone background, launcher tiles and translucent surfaces. Coordinates
//! stay in screen space so damage-only and full repaints sample the same art.
use super::*;

const WALL: &[u8; 90 * 200 * 3] = include_bytes!("../assets/alpine/prism.rgb");
const MOUNTAINS: &[u8; 180 * 400 * 3] = include_bytes!("../assets/alpine/wallpaper.rgb");
const ICONS: &[u8; 8 * 80 * 80 * 2] = include_bytes!("../assets/alpine/icons.argb4444");

#[inline(always)]
fn texel(source: &[u8], width: usize, x: usize, y: usize) -> u32 {
    let p = (y * width + x) * 3;
    u32::from(source[p]) << 16 | u32::from(source[p + 1]) << 8 | u32::from(source[p + 2])
}

// Bilinear sampling without an allocator or floating-point state in EL0.
#[inline(always)]
fn sample<const STEP: usize>(a: u32, b: u32, f: usize) -> u32 {
    let t = STEP - f;
    // STEP is at most eight so neither packed red/blue lane can carry into green.
    let rb = ((a & 0xff00ff) * t as u32 + (b & 0xff00ff) * f as u32) / STEP as u32;
    let g = ((a & 0xff00) * t as u32 + (b & 0xff00) * f as u32) / STEP as u32;
    (rb & 0xff00ff) | (g & 0xff00)
}

pub(super) fn landscape(canvas: &mut Canvas<'_>, model: MobileModel) {
    if model.alternate_accent {
        wallpaper::<4>(canvas, model, MOUNTAINS);
    } else {
        wallpaper::<8>(canvas, model, WALL);
    }
}

fn wallpaper<const STEP: usize>(canvas: &mut Canvas<'_>, model: MobileModel, source: &[u8]) {
    let offset = canvas.design_offset_y_px;
    let width = WIDTH / STEP;
    let height = HEIGHT / STEP;
    let top = (canvas.first_row as i32)
        .max(canvas.clip_top_y_px)
        .max(offset);
    let bottom = (canvas.last_row() as i32)
        .min(canvas.clip_bottom_y_px)
        .min(HEIGHT as i32 + offset);
    let left = canvas.clip_left_x_px.max(0) as usize;
    let right = canvas.clip_right_x_px.min(WIDTH as i32) as usize;
    if left >= right {
        return;
    }
    for y in top..bottom {
        let sy = (y - offset) as usize;
        let r = sy / STEP;
        let t = (r + 1).min(height - 1);
        let fy = sy % STEP;
        let index = canvas.index(left, y as usize);
        let line = &mut canvas.pixels[index..index + right - left];
        let vertical = |col| {
            sample::<STEP>(
                texel(source, width, col, r),
                texel(source, width, col, t),
                fy,
            )
        };
        let mut a = vertical(left / STEP);
        for column in left / STEP..right.div_ceil(STEP) {
            let b = vertical((column + 1).min(width - 1));
            for x in left.max(column * STEP)..right.min(column * STEP + STEP) {
                let mut c = sample::<STEP>(a, b, x % STEP);
                if !model.dark_theme && sy < 128 {
                    c = blend(c, COLOR_WHITE, ((128 - sy) as u32 * 200 / 128).min(185));
                }
                if model.high_contrast {
                    c = blend(c, COLOR_BLACK, 76);
                }
                line[x - left] = c;
            }
            a = b;
        }
    }
}

pub(super) fn glass(canvas: &mut Canvas<'_>, rect: DRect, radius: i32, fill: u32, opacity: u32) {
    let left = rect.x * SCALE;
    let top = rect.y * SCALE + canvas.design_offset_y_px;
    let w = rect.width * SCALE;
    let h = rect.height * SCALE;
    let r = (radius * SCALE).min(w / 2).min(h / 2);
    for y in top.max(canvas.first_row as i32).max(canvas.clip_top_y_px)
        ..(top + h)
            .min(canvas.last_row() as i32)
            .min(canvas.clip_bottom_y_px)
    {
        let dy = (r - (y - top).min(top + h - 1 - y)).max(0);
        let mut inset = 0;
        while (r - inset) * (r - inset) + dy * dy > r * r {
            inset += 1;
        }
        let depth = (y - top).min(top + h - 1 - y);
        let sheen = ((top + h - y) * 30 / h) as u32;
        let tint = blend(fill, COLOR_WHITE, sheen);
        for x in (left + inset).max(canvas.clip_left_x_px)
            ..(left + w - inset).min(canvas.clip_right_x_px)
        {
            let edge = depth.min((x - left).min(left + w - 1 - x) - inset);
            if edge == 0 {
                let distance = (x - left) * 64 / w + (y - top) * 48 / h;
                canvas.blend_pixel(x, y, COLOR_WHITE, (58 + 2 * (56 - distance).abs()) as u32);
            } else {
                let gloss = (5 - edge).max(0) as u32;
                let color = if gloss == 0 {
                    tint
                } else {
                    blend(tint, COLOR_WHITE, gloss * 9)
                };
                canvas.blend_pixel(x, y, color, opacity);
            }
        }
    }
}

// Bilinear ARGB4444 sampling in fixed point. Premultiply *before*
// interpolation so transparent texels never create a dark outline.
#[inline(always)]
fn icon_pixel(index: usize, sx: usize, sy: usize) -> (u32, u32) {
    let p = (sy * 640 + index * 80 + sx) * 2;
    let argb = u32::from(u16::from_le_bytes([ICONS[p], ICONS[p + 1]]));
    let a = argb >> 12;
    let straight = (((argb & 0xf00) << 8) | ((argb & 0xf0) << 4) | (argb & 0xf)) * 17;
    let rgb = if a == 15 {
        straight
    } else {
        blend(0, straight, a * 17)
    };
    (rgb, a * 17)
}

#[inline(always)]
fn sample_icon(index: usize, x: i32, y: i32) -> (u32, u32) {
    let col = (x / 4) as usize;
    let row = (y / 4) as usize;
    let next = (col + 1).min(79);
    let below = (row + 1).min(79);
    let fx = (x & 3) as u32;
    let fy = (y & 3) as u32;
    let (a, aa) = icon_pixel(index, col, row);
    let (b, ab) = icon_pixel(index, next, row);
    let (c, ac) = icon_pixel(index, col, below);
    let (d, ad) = icon_pixel(index, next, below);
    let color = sample::<4>(
        sample::<4>(a, b, fx as usize),
        sample::<4>(c, d, fx as usize),
        fy as usize,
    );
    let alpha = ((aa * (4 - fx) + ab * fx) * (4 - fy) + (ac * (4 - fx) + ad * fx) * fy) / 16;
    if alpha == 0 || alpha == 255 {
        return (color, alpha);
    }
    let channel = |shift: u32| (((color >> shift) & 255) * 255 / alpha).min(255) << shift;
    (channel(16) | channel(8) | channel(0), alpha)
}

pub(super) fn tile(canvas: &mut Canvas<'_>, x: i32, y: i32, size: i32, icon: Icon, pressed: bool) {
    let index = match icon {
        Icon::Phone => 0,
        Icon::Messages => 1,
        Icon::Calculator => 2,
        Icon::Settings => 3,
        Icon::DroidCode => 5,
        Icon::Moon => 6,
        Icon::Palette => 7,
        _ => 4,
    };
    let n = if pressed { size - 8 } else { size };
    let left = x * SCALE - n / 2;
    let top = y * SCALE - n / 2 + canvas.design_offset_y_px;
    for py in top.max(canvas.first_row as i32).max(canvas.clip_top_y_px)
        ..(top + n)
            .min(canvas.last_row() as i32)
            .min(canvas.clip_bottom_y_px)
    {
        let sy = (((py - top) * 320 + 160) / n - 2).clamp(0, 316);
        for px in left.max(canvas.clip_left_x_px)..(left + n).min(canvas.clip_right_x_px) {
            let sx = (((px - left) * 320 + 160) / n - 2).clamp(0, 316);
            let (rgb, alpha) = sample_icon(index, sx, sy);
            canvas.blend_pixel(
                px,
                py,
                if pressed {
                    blend(rgb, COLOR_BLACK, 44)
                } else {
                    rgb
                },
                alpha,
            );
        }
    }
}

pub(super) const SHORTCUTS: [ShellRect; 4] = [
    ShellRect::new(20, 408, 170, 190),
    ShellRect::new(190, 408, 170, 190),
    ShellRect::new(360, 408, 170, 190),
    ShellRect::new(530, 408, 170, 190),
];
pub(super) const DRAWER: ShellRect = ShellRect::new(238, 1242, 244, 92);

pub(super) fn shortcuts(model: MobileModel) -> [MobilePressedTarget; 4] {
    [
        MobilePressedTarget::HomeLibrary,
        drawer_android_pressed_target(model),
        MobilePressedTarget::Theme,
        MobilePressedTarget::Accent,
    ]
}

pub(super) fn home(canvas: &mut Canvas<'_>, model: MobileModel) {
    landscape(canvas, model);
    let date = languages::date(model.time, model.language, false);
    glass(
        canvas,
        DRect::new(30, 48, 300, 122),
        36,
        0x00152755,
        if model.high_contrast { 240 } else { 68 },
    );
    draw_time_center(
        canvas,
        180,
        68,
        model.time,
        MobileTextRole::Display,
        COLOR_WHITE,
    );
    canvas.text_center(180, 134, date.as_str(), MobileTextRole::Body, 0x00e5e8ff);

    let targets = shortcuts(model);
    let items = [
        (52, Icon::Info, "Library"),
        (138, Icon::DroidCode, "Android"),
        (224, Icon::Moon, "Theme"),
        (310, Icon::Palette, "Colors"),
    ];
    for (i, (x, icon, label)) in items.into_iter().enumerate() {
        let pressed = model.is_pressed(targets[i]);
        if i == 1 && model.android_installed_app.installed {
            if pressed {
                canvas.circle(x, 244, 31, model.accent());
            }
            draw_installed_app_icon(canvas, x, 244, model.android_installed_app);
        } else {
            tile(canvas, x, 244, 112, icon, pressed);
        }
        let mut caption = languages::translate(model.language, label);
        if i == 1 && model.android_installed_app.installed {
            caption = model.android_installed_app.title.as_str();
        }
        canvas.text_center_fitted(x, 280, caption, MobileTextRole::Label, 160, COLOR_WHITE);
    }

    let active = model.is_pressed(MobilePressedTarget::HomeHandle);
    glass(
        canvas,
        DRect::new(139, 631, 82, 26),
        13,
        0x0018214c,
        if active { 214 } else { 125 },
    );
    draw_icon(
        canvas,
        155,
        644,
        IconSize::Status,
        COLOR_WHITE,
        Icon::ChevronUp,
    );
    canvas.text_center(189, 636, "Apps", MobileTextRole::Label, COLOR_WHITE);

    glass(
        canvas,
        DRect::new(9, 670, 342, 94),
        37,
        0x001b315a,
        if model.high_contrast { 232 } else { 107 },
    );
    for (x, icon, target, label) in [
        (52, Icon::Phone, MobilePressedTarget::Phone, "Phone"),
        (
            138,
            Icon::Messages,
            MobilePressedTarget::Messages,
            "Messages",
        ),
        (
            224,
            Icon::Calculator,
            MobilePressedTarget::Calculator,
            "Calculator",
        ),
        (
            310,
            Icon::Settings,
            MobilePressedTarget::Settings,
            "Settings",
        ),
    ] {
        tile(canvas, x, 708, 114, icon, model.is_pressed(target));
        canvas.text_center_fitted(
            x,
            740,
            languages::translate(model.language, label),
            MobileTextRole::Label,
            158,
            COLOR_WHITE,
        );
    }
}
