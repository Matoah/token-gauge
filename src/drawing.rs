use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, AnyThread};
use objc2_app_kit::{
    NSBezierPath, NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSColorSpace, NSDeviceRGBColorSpace,
    NSFont, NSFontDescriptorSystemDesignRounded, NSFontWeightMedium,
    NSFontWeightRegular, NSFontWeightSemibold, NSGraphicsContext, NSImage, NSMutableParagraphStyle, NSParagraphStyle,
    NSTextAlignment,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSArray, NSDictionary, NSString,
};

use crate::config::{Platform, StatusBarDisplayMode};
use crate::models::{
    balance_color, format_thousands, window_color, SchemeColor,
};
use crate::models::{usage_color, OpenCodeGoSummary, UsageSummary};

/// 进度颜色 → NSColor
pub fn ns_color_for_scheme(color: SchemeColor) -> Retained<NSColor> {
    match color {
        SchemeColor::Green => unsafe { NSColor::systemGreenColor() },
        SchemeColor::Blue => unsafe { NSColor::systemBlueColor() },
        SchemeColor::Red => unsafe { NSColor::systemRedColor() },
        SchemeColor::Gray => unsafe { NSColor::systemGrayColor() },
    }
}

/// 百分比文字颜色（非系统颜色语义）
pub fn scheme_color_name(color: SchemeColor) -> &'static str {
    match color {
        SchemeColor::Green => "green",
        SchemeColor::Blue => "blue",
        SchemeColor::Red => "red",
        SchemeColor::Gray => "gray",
    }
}

pub fn label_color_for_unused() -> Retained<NSColor> { label_color() }

pub fn label_color() -> Retained<NSColor> {
    unsafe { NSColor::labelColor() }
}

pub fn secondary_label_color() -> Retained<NSColor> {
    unsafe { NSColor::secondaryLabelColor() }
}

pub fn separator_color() -> Retained<NSColor> {
    unsafe { NSColor::separatorColor() }
}

pub fn orange_color() -> Retained<NSColor> {
    unsafe { NSColor::systemOrangeColor() }
}

pub fn red_color() -> Retained<NSColor> {
    unsafe { NSColor::systemRedColor() }
}

pub fn accent_color() -> Retained<NSColor> {
    unsafe { NSColor::controlAccentColor() }
}

/// 圆角数字字体（SF Rounded，等宽数字近似）
pub fn rounded_font(size: f64, weight: f64) -> Retained<NSFont> {
    let base = unsafe { NSFont::systemFontOfSize_weight(size, weight) };
    let descriptor = base.fontDescriptor();
    if let Some(rounded) = descriptor.fontDescriptorWithDesign(unsafe {
        NSFontDescriptorSystemDesignRounded
    }) {
        if let Some(font) = NSFont::fontWithDescriptor_size(&rounded, size) {
            return font;
        }
    }
    base
}

/// 等宽数字系统字体
pub fn mono_digit_font(size: f64, weight: f64) -> Retained<NSFont> {
    unsafe { NSFont::monospacedDigitSystemFontOfSize_weight(size, weight) }
}

pub fn system_font(size: f64) -> Retained<NSFont> {
    unsafe { NSFont::systemFontOfSize(size) }
}

pub fn system_font_weight(size: f64, weight: f64) -> Retained<NSFont> {
    unsafe { NSFont::systemFontOfSize_weight(size, weight) }
}

/// 在已绑定的 NSGraphicsContext 中以指定字体/颜色绘制单行文本。
/// rect 采用「左上原点」坐标系（调用方应设置 flipped context 或做转换）。
pub fn draw_text_lines(
    text: &str,
    font: &NSFont,
    color: &NSColor,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) {
    let attrs = text_attributes(font, color, None);
    let string = NSString::from_str(text);
    unsafe {
        let _: () = msg_send![
            &string,
            drawWithRect: CGRect::new(CGPoint::new(x, y), CGSize::new(width, height)),
            options: 0usize,
            attributes: &*attrs,
            context: std::ptr::null_mut::<AnyObject>()
        ];
    }
}

/// 单行文本尺寸（无宽度限制）
pub fn text_size(text: &str, font: &NSFont) -> CGSize {
    let attrs = text_attributes(font, &label_color(), None);
    let string = NSString::from_str(text);
    unsafe { msg_send![&string, sizeWithAttributes: &*attrs] }
}

pub fn text_attributes(
    font: &NSFont,
    color: &NSColor,
    paragraph: Option<&NSParagraphStyle>,
) -> Retained<NSDictionary<objc2_foundation::NSAttributedStringKey, AnyObject>> {
    let keys: [&objc2_foundation::NSAttributedStringKey; 2] = unsafe {
        [
            objc2_app_kit::NSFontAttributeName,
            objc2_app_kit::NSForegroundColorAttributeName,
        ]
    };
    let font_obj: &AnyObject = font.as_ref();
    let color_obj: &AnyObject = color.as_ref();
    if let Some(p) = paragraph {
        let keys3: [&objc2_foundation::NSAttributedStringKey; 3] = unsafe {
            [
                objc2_app_kit::NSFontAttributeName,
                objc2_app_kit::NSForegroundColorAttributeName,
                objc2_app_kit::NSParagraphStyleAttributeName,
            ]
        };
        let p_obj: &AnyObject = p.as_ref();
        return NSDictionary::from_slices(&keys3, &[font_obj, color_obj, p_obj]);
    }
    NSDictionary::from_slices(&keys, &[font_obj, color_obj])
}

/// 在 flipped 坐标系中绘制文本并返回其尺寸（自动换行/不换行由 width 控制）
pub fn draw_attributed_text(text: &str, attrs: &NSDictionary<objc2_foundation::NSAttributedStringKey, AnyObject>, x: f64, y: f64, width: f64, height: f64) {
    let string = NSString::from_str(text);
    unsafe {
        let _: () = msg_send![
            &string,
            drawWithRect: CGRect::new(CGPoint::new(x, y), CGSize::new(width, height)),
            options: 0usize,
            attributes: &*attrs,
            context: std::ptr::null_mut::<AnyObject>()
        ];
    }
}

/// 创建绘图用位图上下文（RGBA 预乘，左上原点 flipped=false，单位为像素），返回 (bitmapRep, graphicsContext)
fn make_bitmap_context(pixel_width: usize, pixel_height: usize) -> Option<(Retained<NSBitmapImageRep>, Retained<NSGraphicsContext>)> {
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            pixel_width as isize,
            pixel_height as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            pixel_width as isize * 4,
            32,
        )
    }?;
    let ctx = unsafe { NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep) }?;
    Some((rep, ctx))
}

/// 将 NSBitmapImageRep 编码为 PNG 字节
pub fn png_bytes(rep: &NSBitmapImageRep) -> Vec<u8> {
    let props = NSDictionary::<objc2_app_kit::NSBitmapImageRepPropertyKey, AnyObject>::new();
    let data = unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)
    };
    data.map(|d| d.to_vec()).unwrap_or_default()
}

/// 以 bg 颜色填充 rect
pub fn fill_rect(rect: CGRect, color: &NSColor) {
    color.setFill();
    NSBezierPath::fillRect(rect);
}

/// 填充圆角矩形
pub fn fill_rounded_rect(rect: CGRect, radius: f64, color: &NSColor) {
    color.setFill();
    let path = unsafe { NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius) };
    path.fill();
}

/// 填充椭圆
pub fn fill_oval(rect: CGRect, color: &NSColor) {
    color.setFill();
    let path = NSBezierPath::bezierPathWithOvalInRect(rect);
    path.fill();
}

/// 描边椭圆（圆环轨道/进度弧）
pub fn stroke_oval(rect: CGRect, color: &NSColor, line_width: f64) {
    color.setStroke();
    let path = NSBezierPath::bezierPathWithOvalInRect(rect);
    path.setLineWidth(line_width);
    path.stroke();
}

/// 绘制圆弧（trim）：从 start_angle 到 end_angle，逆时针（NSBezierPath 使用度，0 度在 +x 轴）
pub fn stroke_arc_trim(
    rect: CGRect,
    start_fraction: f64,
    end_fraction: f64,
    color: &NSColor,
    line_width: f64,
    round_cap: bool,
) {
    // 与 SwiftUI Circle().trim(from:to:).rotationEffect(-90°) 语义一致：
    // 0 在 12 点方向、从左往右看顺时针增长。
    // 使用 CGContext 原生弧线绘制：角度以 +x 为 0、在 CG 坐标系（y 向上）中逆时针增长，
    // 而 SwiftUI 的 0→360 是视觉顺时针（即 CG 中的角度递减）。所以用 start = -90 + start*360、
    // 转为 CG 角度：cg_start = -(start_angle) 等；clockwise 参数在 y 向上坐标系中为 1 表示顺时针。
    let center_x = rect.origin.x + rect.size.width / 2.0;
    let center_y = rect.origin.y + rect.size.height / 2.0;
    let radius = rect.size.width / 2.0;
    let start_angle = -90.0 + start_fraction * 360.0;
    let end_angle = -90.0 + end_fraction * 360.0;
    let ctx = unsafe { NSGraphicsContext::currentContext() };
    let Some(ctx) = ctx else { return };
    let cg = ctx.CGContext();
    // 先把该弧构建为 CGPath 再用 NSBezierPath(cgPath) 绘制，以共享 NSColor 的描边/圆角设置。
    // 起点：12 点方向加上起始角度偏移（视觉坐标）
    unsafe {
        let radians_start = (start_angle).to_radians();
        let radians_end = (end_angle).to_radians();
        let sx = center_x + radius * radians_start.cos();
        let sy = center_y + radius * radians_start.sin();
        objc2_core_graphics::CGContext::move_to_point(Some(&cg), sx, sy);
        // flipped 视图坐标系 y 向下：CG 数学逆时针（clockwise=0）在视觉上为顺时针，
        // 正好对应 SwiftUI trim 从 12 点视觉顺时针增长；非 flipped 时用 1。
        let clockwise = if ctx.isFlipped() { 0 } else { 1 };
        objc2_core_graphics::CGContext::add_arc(
            Some(&cg),
            center_x,
            center_y,
            radius,
            radians_start,
            radians_end,
            clockwise,
        );
    }
    let _ = round_cap;
    // 直接在当前 CGContext 上描边：save gstate、设线宽/端点、stroke、restore
    unsafe {
        objc2_core_graphics::CGContext::save_g_state(Some(&cg));
        objc2_core_graphics::CGContext::set_line_width(Some(&cg), line_width);
        objc2_core_graphics::CGContext::set_line_cap(
            Some(&cg),
            if round_cap {
                objc2_core_graphics::CGLineCap::Round
            } else {
                objc2_core_graphics::CGLineCap::Butt
            },
        );
        objc2_core_graphics::CGContext::set_line_join(
            Some(&cg),
            objc2_core_graphics::CGLineJoin::Round,
        );
        let cg_color = color.CGColor();
        objc2_core_graphics::CGContext::set_stroke_color_with_color(Some(&cg), Some(&cg_color));
        objc2_core_graphics::CGContext::stroke_path(Some(&cg));
        objc2_core_graphics::CGContext::restore_g_state(Some(&cg));
    }
}

/// 格式化金额（千分位两位小数）
pub fn money(value: f64) -> String {
    format_label_number(value) // 复用本地逻辑
}

/// 带千分位的数值文本（整数）
pub fn grouped_int(value: i64) -> String {
    format_thousands(value)
}

/// 本地浮点两位小数格式化（与 BalanceSummary::amount_text 一致）
fn format_label_number(value: f64) -> String {
    crate::models::format_amount(value)
}

/// 从 NSImage 提取 PNG 字节（用于调试 / 图标处理）
pub fn image_png_bytes(image: &NSImage) -> Vec<u8> {
    unsafe {
        let tiff = image.TIFFRepresentation();
        if let Some(data) = tiff {
            if let Some(rep) = NSBitmapImageRep::imageRepWithData(&data) {
                return png_bytes(&rep);
            }
        }
    }
    Vec::new()
}

// ===== 菜单栏状态帧渲染 =====

/// 生成菜单栏帧的 1x/2x 位图对应的 NSImage，采用点尺寸 point_size（单位 pt）
/// 采用与 SwiftUI 布局一致：图标 + 彩点 + 数值
pub struct StatusFrameRenderer;

impl StatusFrameRenderer {
    /// 渲染单个平台帧。point_size 为 1x 点尺寸。返回 NSImage（含 1x/2x 两档表示）。
    pub fn render(state: &crate::state::AppState, platform: Option<Platform>, point_size: CGSize) -> Option<Retained<NSImage>> {
        let width_px = point_size.width.round() as usize;
        let height_px = point_size.height.round() as usize;
        if width_px == 0 || height_px == 0 {
            return None;
        }
        let mut reps: Vec<Retained<objc2_app_kit::NSImageRep>> = Vec::new();
        for scale in [1usize, 2usize] {
            let Some(rep) = Self::render_rep(state, platform, width_px * scale, height_px * scale, scale) else {
                continue;
            };
            reps.push(rep.into_super());
        }
        if reps.is_empty() {
            return None;
        }
        let image = unsafe { NSImage::initWithSize(NSImage::alloc(), point_size) };
        let arr = NSArray::from_retained_slice(&reps);
        unsafe {
            image.addRepresentations(&arr);
        }
        Some(image)
    }

    pub fn render_rep(
        state: &crate::state::AppState,
        platform: Option<Platform>,
        pixel_width: usize,
        pixel_height: usize,
        scale: usize,
    ) -> Option<Retained<NSBitmapImageRep>> {
        let (rep, base_ctx) = make_bitmap_context(pixel_width, pixel_height)?;
        let point_size = CGSize::new(pixel_width as f64 / scale as f64, pixel_height as f64 / scale as f64);
        let mtm = objc2::MainThreadMarker::new()?;
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        let appearance = app.effectiveAppearance();
        // 用 flipped = true 的 NSGraphicsContext 包装位图 CGContext（左上原点，单位为像素），
        // 再通过 CTM 缩放到 pt：先按 1/scale 缩放即可（flipped 已处理 y 轴）。
        let cg = base_ctx.CGContext();
        unsafe {
            let m = objc2_core_graphics::CGAffineTransformMake(
                scale as f64,
                0.0,
                0.0,
                -(scale as f64),
                0.0,
                point_size.height * scale as f64,
            );
            objc2_core_graphics::CGContext::concat_ctm(Some(&cg), m);
        }
        let ctx = unsafe { NSGraphicsContext::graphicsContextWithCGContext_flipped(&cg, true) };
        let prev = NSGraphicsContext::currentContext();
        NSGraphicsContext::setCurrentContext(Some(&ctx));

        let result_cell = std::cell::Cell::new(false);
        // 解析动态颜色（labelColor 等）需要按当前应用外观进行
        appearance.performAsCurrentDrawingAppearance(&block2::RcBlock::new(|| {
            result_cell.set(Self::draw_frame(state, platform, point_size, true));
        }));
        let result = result_cell.get();

        NSGraphicsContext::setCurrentContext(prev.as_deref());
        if result {
            rep.setSize(point_size);
            Some(rep)
        } else {
            None
        }
    }

    fn draw_frame(
        state: &crate::state::AppState,
        platform: Option<Platform>,
        size: CGSize,
        _flipped: bool,
    ) -> bool {
        // 布局常量（对应 SwiftUI 版）
        let display_mode = state.config.display_mode;
        match display_mode {
            StatusBarDisplayMode::Normal => {
                let mut x = 0.0f64;
                let h = size.height;
                if let Some(platform) = platform {
                    if let Some(icon) = crate::platform_icon::PlatformIcon::default_icon(platform) {
                        let icon_height = status_icon_height(platform);
                        let icon_w = icon_height * icon.size().width / icon.size().height.max(1.0);
                        let rect = CGRect::new(CGPoint::new(x, (h - icon_height) / 2.0), CGSize::new(icon_w, icon_height));
                        icon.drawInRect(rect);
                        x += icon_w + 3.0;
                    }
                }
                let values_x = x;
                // values
                match platform {
                    Some(Platform::Zhipu) => {
                        let five = state.zhipu_usage.as_ref().and_then(|u| u.five_hour.as_ref());
                        let weekly = state.zhipu_usage.as_ref().and_then(|u| u.weekly.as_ref());
                        let row_h = h / 2.0;
                        let _ = Self::draw_dot_text(
                            &format!(
                                "{}%",
                                five
                                    .map(|d| d.display_percent(state.config.usage_display_scheme))
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "--%".to_string())
                            ),
                            ns_color_for_scheme(usage_color(five, state.config.color_display_scheme, UsageSummary::FIVE_HOUR_WINDOW_MINUTES, chrono::Utc::now())),
                            values_x, 0.0, row_h, size.width,
                        );
                        let _ = Self::draw_dot_text(
                            &format!(
                                "{}%",
                                weekly
                                    .map(|d| d.display_percent(state.config.usage_display_scheme))
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "--%".to_string())
                            ),
                            ns_color_for_scheme(usage_color(weekly, state.config.color_display_scheme, UsageSummary::WEEKLY_WINDOW_MINUTES, chrono::Utc::now())),
                            values_x, row_h, row_h, size.width,
                        );
                    }
                    Some(Platform::DeepSeek) => {
                        let text = state
                            .deepseek_balance
                            .as_ref()
                            .map(|b| b.display_text())
                            .unwrap_or_else(|| "¥--".to_string());
                        let color = ns_color_for_scheme(balance_color(
                            state.deepseek_balance.as_ref(),
                            state.config.deepseek.low_balance_threshold,
                        ));
                        Self::draw_dot_text(&text, color, values_x, 0.0, h, size.width);
                    }
                    Some(Platform::OpenCodeGo) => {
                        let rolling = state.opencode_go_usage.as_ref().and_then(|u| u.rolling.as_ref());
                        let weekly = state.opencode_go_usage.as_ref().and_then(|u| u.weekly.as_ref());
                        let row_h = h / 2.0;
                        Self::draw_dot_text(
                            &rolling
                                .map(|w| w.percent_text(state.config.usage_display_scheme))
                                .unwrap_or_else(|| "--%".to_string()),
                            ns_color_for_scheme(window_color(rolling, state.config.color_display_scheme, OpenCodeGoSummary::ROLLING_WINDOW_MINUTES, chrono::Utc::now())),
                            values_x, 0.0, row_h, size.width,
                        );
                        Self::draw_dot_text(
                            &weekly
                                .map(|w| w.percent_text(state.config.usage_display_scheme))
                                .unwrap_or_else(|| "--%".to_string()),
                            ns_color_for_scheme(window_color(weekly, state.config.color_display_scheme, OpenCodeGoSummary::WEEKLY_WINDOW_MINUTES, chrono::Utc::now())),
                            values_x, row_h, row_h, size.width,
                        );
                    }
                    None => {
                        Self::draw_dot_text("--%", unsafe { NSColor::systemGrayColor() }, 0.0, 0.0, h, size.width);
                    }
                }
                true
            }
            StatusBarDisplayMode::Minimal => {
                if let Some(platform) = platform {
                    if let Some(icon) = crate::platform_icon::PlatformIcon::default_icon(platform) {
                        let color = match platform {
                            Platform::Zhipu => ns_color_for_scheme(usage_color(
                                state.zhipu_usage.as_ref().and_then(|u| u.five_hour.as_ref()),
                                state.config.color_display_scheme,
                                UsageSummary::FIVE_HOUR_WINDOW_MINUTES,
                                chrono::Utc::now(),
                            )),
                            Platform::DeepSeek => ns_color_for_scheme(balance_color(
                                state.deepseek_balance.as_ref(),
                                state.config.deepseek.low_balance_threshold,
                            )),
                            Platform::OpenCodeGo => ns_color_for_scheme(window_color(
                                state.opencode_go_usage.as_ref().and_then(|u| u.rolling.as_ref()),
                                state.config.color_display_scheme,
                                OpenCodeGoSummary::ROLLING_WINDOW_MINUTES,
                                chrono::Utc::now(),
                            )),
                        };
                        let tinted = crate::platform_icon::PlatformIcon::tinted_silhouette(&icon, &color);
                        let icon_height = status_icon_height(platform);
                        let icon_w = if icon.size().height > 0.0 {
                            icon_height * icon.size().width / icon.size().height
                        } else {
                            icon_height
                        };
                        let rect = CGRect::new(
                            CGPoint::new((size.width - icon_w) / 2.0, (size.height - icon_height) / 2.0),
                            CGSize::new(icon_w, icon_height),
                        );
                        tinted.drawInRect(rect);
                        return true;
                    }
                }
                // 无平台占位：slash.circle（灰色）
                let gray = unsafe { NSColor::systemGrayColor() };
                let r = 7.0;
                let rect = CGRect::new(
                    CGPoint::new(size.width / 2.0 - r, size.height / 2.0 - r),
                    CGSize::new(r * 2.0, r * 2.0),
                );
                stroke_oval(rect, &gray, 1.2);
                true
            }
        }
    }

    /// 绘制「彩点 + 文本」行，返回结束 x 坐标
    fn draw_dot_text(text: &str, color: Retained<NSColor>, x: f64, y: f64, row_height: f64, _max_width: f64) -> f64 {
        let dot_d = 5.5;
        let dot_rect = CGRect::new(
            CGPoint::new(x, y + (row_height - dot_d) / 2.0),
            CGSize::new(dot_d, dot_d),
        );
        fill_oval(dot_rect, &color);
        let text_x = x + dot_d + 3.0;
        let font = rounded_font(9.0, unsafe { NSFontWeightSemibold });
        let attrs = text_attributes(&font, &label_color(), None);
        let string = NSString::from_str(text);
        let size: CGSize = unsafe { msg_send![&string, sizeWithAttributes: &*attrs] };
        let point = CGPoint::new(text_x, y + (row_height - size.height) / 2.0);
        unsafe {
            let _: () = msg_send![
                &string,
                drawAtPoint: point,
                withAttributes: &*attrs
            ];
        }
        text_x + size.width
    }

    /// 计算各启用平台中最大帧宽度（1x 点尺寸）
    pub fn max_frame_width(state: &crate::state::AppState) -> (f64, f64) {
        let platforms = state.config.enabled_platforms();
        let candidates: Vec<Option<Platform>> = if platforms.is_empty() {
            vec![None]
        } else {
            platforms.iter().map(|p| Some(*p)).collect()
        };
        let mut max_w = 0.0f64;
        let mut max_h = 0.0f64;
        for p in candidates {
            let (w, h) = Self::measure_frame(state, p);
            if w > max_w {
                max_w = w;
            }
            if h > max_h {
                max_h = h;
            }
        }
        (max_w, max_h)
    }

    /// 测量单帧尺寸（不需要实际绘制到屏幕，用离屏位图即可）
    pub fn measure_frame(state: &crate::state::AppState, platform: Option<Platform>) -> (f64, f64) {
        // 通过成本较低的布局估算与绘制测量结合：直接渲染临时 bitmap 并取内容边界
        // 为简化，用文本 attr 尺寸 + 图标尺寸估算
        let h = 22.0f64;
        match state.config.display_mode {
            StatusBarDisplayMode::Minimal => {
                if let Some(platform) = platform {
                    if let Some(icon) = crate::platform_icon::PlatformIcon::default_icon(platform) {
                        let icon_h = status_icon_height(platform);
                        let icon_w = if icon.size().height > 0.0 {
                            icon_h * icon.size().width / icon.size().height
                        } else {
                            icon_h
                        };
                        return (icon_w + 8.0, h);
                    }
                }
                (16.0 + 8.0, h)
            }
            StatusBarDisplayMode::Normal => {
                let mut w = 0.0;
                if let Some(platform) = platform {
                    if let Some(icon) = crate::platform_icon::PlatformIcon::default_icon(platform) {
                        let icon_h = status_icon_height(platform);
                        let icon_w = if icon.size().height > 0.0 {
                            icon_h * icon.size().width / icon.size().height
                        } else {
                            icon_h
                        };
                        w += icon_w + 3.0;
                    }
                    let rows: Vec<String> = match platform {
                        Platform::Zhipu => {
                            let five = state.zhipu_usage.as_ref().and_then(|u| u.five_hour.as_ref());
                            let weekly = state.zhipu_usage.as_ref().and_then(|u| u.weekly.as_ref());
                            vec![
                                five.map(|d| format!("{}%", d.display_percent(state.config.usage_display_scheme))).unwrap_or_else(|| "--%".to_string()),
                                weekly.map(|d| format!("{}%", d.display_percent(state.config.usage_display_scheme))).unwrap_or_else(|| "--%".to_string()),
                            ]
                        }
                        Platform::DeepSeek => vec![state
                            .deepseek_balance
                            .as_ref()
                            .map(|b| b.display_text())
                            .unwrap_or_else(|| "¥--".to_string())],
                        Platform::OpenCodeGo => {
                            let rolling = state.opencode_go_usage.as_ref().and_then(|u| u.rolling.as_ref());
                            let weekly = state.opencode_go_usage.as_ref().and_then(|u| u.weekly.as_ref());
                            vec![
                                rolling.map(|w| w.percent_text(state.config.usage_display_scheme)).unwrap_or_else(|| "--%".to_string()),
                                weekly.map(|w| w.percent_text(state.config.usage_display_scheme)).unwrap_or_else(|| "--%".to_string()),
                            ]
                        }
                    };
                    let font = rounded_font(9.0, unsafe { NSFontWeightSemibold });
                    let attrs = text_attributes(&font, &label_color(), None);
                    let mut max_row = 0.0f64;
                    for t in rows {
                        let s = NSString::from_str(&t);
                        let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
                        max_row = max_row.max(size.width);
                    }
                    w += 5.5 + 3.0 + max_row;
                } else {
                    w += 5.5 + 3.0;
                    let font = rounded_font(9.0, unsafe { NSFontWeightSemibold });
                    let attrs = text_attributes(&font, &label_color(), None);
                    let s = NSString::from_str("--%");
                    let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
                    w += size.width;
                }
                (w + 8.0, h)
            }
        }
    }
}

pub fn render_debug2(state: &crate::state::AppState, platform: Option<Platform>, width_pt: f64, height_pt: f64, scale: usize) -> Vec<u8> {
    let pixel_w = (width_pt * scale as f64).round() as usize;
    let pixel_h = (height_pt * scale as f64).round() as usize;
    match StatusFrameRenderer::render_rep(state, platform, pixel_w, pixel_h, scale) {
        Some(rep) => png_bytes(&rep),
        None => Vec::new(),
    }
}

pub fn status_icon_height(platform: Platform) -> f64 {
    match platform {
        Platform::Zhipu => 19.0,
        Platform::DeepSeek | Platform::OpenCodeGo => 14.0,
    }
}

/// 供配置窗口/详情使用的字体包装
pub fn semibold(size: f64) -> Retained<NSFont> {
    system_font_weight(size, unsafe { NSFontWeightSemibold })
}

pub fn regular(size: f64) -> Retained<NSFont> {
    system_font_weight(size, unsafe { NSFontWeightRegular })
}

pub fn medium(size: f64) -> Retained<NSFont> {
    system_font_weight(size, unsafe { NSFontWeightMedium })
}

/// 让 NSColor 以 sRGB 分量输出
pub fn color_components(color: &NSColor) -> (f64, f64, f64, f64) {
    let converted = unsafe { color.colorUsingColorSpace(&NSColorSpace::deviceRGBColorSpace()) };
    match converted {
        Some(c) => (
            c.redComponent(),
            c.greenComponent(),
            c.blueComponent(),
            c.alphaComponent(),
        ),
        None => (0.0, 0.0, 0.0, 1.0),
    }
}

pub fn make_paragraph_style(alignment: NSTextAlignment) -> Retained<NSParagraphStyle> {
    let style = NSMutableParagraphStyle::new();
    style.setAlignment(alignment);
    style.into_super()
}
