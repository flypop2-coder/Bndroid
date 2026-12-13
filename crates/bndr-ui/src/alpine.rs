//! Phone background, launcher tiles and translucent surfaces. Coordinates
//! stay in screen space so damage-only and full repaints sample the same art.
use super::*;

const WALL: &[u8; 180 * 400 * 3] = include_bytes!("../assets/alpine/wallpaper.rgb");
const ICONS: &[u8; 8 * 80 * 80 * 2] = include_bytes!("../assets/alpine/icons.argb4444");

#[inline(always)]
fn texel(x: usize, y: usize) -> u32 {
    let p = (y * 180 + x) * 3;
    u32::from(WALL[p]) << 16 | u32::from(WALL[p + 1]) << 8 | u32::from(WALL[p + 2])
}

// Bilinear sampling without an allocator or floating-point state in EL0.
#[inline(always)]
fn quarter(a: u32, b: u32, f: u32) -> u32 {
    let rb = ((a & 0xff00ff) * (4 - f) + (b & 0xff00ff) * f) >> 2;
    let g = ((a & 0xff00) * (4 - f) + (b & 0xff00) * f) >> 2;
    (rb & 0xff00ff) | (g & 0xff00)
}

pub(super) fn landscape(canvas: &mut Canvas<'_>, model: MobileModel) {
    let offset = canvas.design_offset_y_px;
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
        let r = sy / 4;
        let t = (r + 1).min(399);
        let fy = (sy & 3) as u32;
        let index = canvas.index(left, y as usize);
        let line = &mut canvas.pixels[index..index + right - left];
        let mut a = quarter(texel(left / 4, r), texel(left / 4, t), fy);
        for column in left / 4..right.div_ceil(4) {
            let next = (column + 1).min(179);
            let b = quarter(texel(next, r), texel(next, t), fy);
            for x in left.max(column * 4)..right.min(column * 4 + 4) {
                let mut c = quarter(a, b, (x & 3) as u32);
                if model.alternate_accent {
                    c = ((c & 0xff) << 16) | (c & 0xff00) | (c >> 16);
                }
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
        let rim = y == top || y == top + h - 1;
        let tint = blend(fill, COLOR_WHITE, ((top + h - y) * 21 / h) as u32);
        for x in (left + inset).max(canvas.clip_left_x_px)
            ..(left + w - inset).min(canvas.clip_right_x_px)
        {
            if rim || x == left + inset || x == left + w - inset - 1 {
                canvas.blend_pixel(x, y, COLOR_WHITE, 100);
            } else {
                canvas.blend_pixel(x, y, tint, opacity);
            }
        }
    }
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
        let sy = ((py - top) * 80 + 40) / n;
        for px in left.max(canvas.clip_left_x_px)..(left + n).min(canvas.clip_right_x_px) {
            let sx = ((px - left) * 80 + 40) / n;
            let p = ((sy.min(79) * 640 + index * 80 + sx.min(79)) * 2) as usize;
            let value = u32::from(u16::from_le_bytes([ICONS[p], ICONS[p + 1]]));
            let rgb = (((value & 0xf00) << 8) | ((value & 0xf0) << 4) | (value & 0xf)) * 17;
            let alpha = (value >> 12) * 17;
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
        DRect::new(10, 670, 340, 94),
        32,
        0x00465278,
        if model.high_contrast { 232 } else { 145 },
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
        tile(canvas, x, 708, 112, icon, model.is_pressed(target));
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
