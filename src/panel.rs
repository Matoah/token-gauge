use std::cell::RefCell;
use std::rc::Rc;

use chrono::Utc;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSFontWeightRegular, NSFontWeightSemibold, NSImage, NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{ns_string, NSString};

use crate::config::{DataDisplayMode, Platform};
use crate::drawing::{
    accent_color, fill_oval, fill_rounded_rect, fill_rect, label_color, medium, mono_digit_font,
    ns_color_for_scheme, orange_color, red_color, rounded_font,
    secondary_label_color, semibold, separator_color, stroke_arc_trim,
    system_font, system_font_weight, text_attributes,
};
use crate::models::{
    balance_color, format_thousands, reset_date_time,
    short_reset_date_time, usage_color, window_color, window_elapsed_fraction, BalanceSummary,
    OpenCodeGoSummary, QuotaDetail, UsageSummary,
};
use crate::state::AppState;

/// 详情面板可点击区域类型
#[derive(Debug, Clone)]
pub enum HitTarget {
    /// 页签：切换选中平台
    Tab(Platform),
    /// 右上角配置齿轮
    OpenConfig,
}

#[derive(Debug, Clone)]
pub struct HitRect {
    pub rect: CGRect,
    pub target: HitTarget,
}

/// 详情面板视图：顶部页签/标题 + 内容区（文本或图表），支持点击切换页签与打开配置
pub struct DetailsPanelState {
    /// 用户点选的页签；未点选或所选平台已停用时回落到第一个启用平台
    pub selected_platform: Option<Platform>,
    /// 上一次布局的点击区域
    pub hit_rects: Vec<HitRect>,
    /// 悬停的配置按钮
    pub config_hover: bool,
    /// 打开配置窗口回调
    pub on_open_config: Option<Box<dyn FnMut()>>,
    /// 点击后请求重绘回调
    pub request_redraw: Option<Box<dyn FnMut()>>,
    /// 面板固定宽高（由布局计算）
    pub size: CGSize,
}

/// 包装 AppState 的共享引用
pub type SharedState = Rc<RefCell<AppState>>;

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PanelIvars]
    pub struct DetailsPanelView;

    unsafe impl NSObjectProtocol for DetailsPanelView {}

    impl DetailsPanelView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty_rect: CGRect) {
            let _ = dirty_rect;
            self.render();
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &objc2_app_kit::NSEvent) {
            let ivars = self.ivars();
            let point = unsafe { event.locationInWindow() };
            let point = self.convertPoint_fromView(point, None);
            let target = {
                let panel = ivars.panel.borrow();
                panel.hit_rects.iter().find(|h| {
                    point.x >= h.rect.origin.x
                        && point.x <= h.rect.origin.x + h.rect.size.width
                        && point.y >= h.rect.origin.y
                        && point.y <= h.rect.origin.y + h.rect.size.height
                }).map(|h| h.target.clone())
            };
            match target {
                Some(HitTarget::Tab(platform)) => {
                    {
                        let mut panel = ivars.panel.borrow_mut();
                        panel.selected_platform = Some(platform);
                    }
                    self.setNeedsDisplay(true);
                }
                Some(HitTarget::OpenConfig) => {
                    // 先取出回调并释放 panel 借用，避免回调内触发重绘时 borrow 冲突
                    let cb = ivars.panel.borrow_mut().on_open_config.take();
                    if let Some(mut cb) = cb {
                        cb();
                        ivars.panel.borrow_mut().on_open_config = Some(cb);
                    }
                }
                None => {}
            }
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            unsafe {
                let _: () = msg_send![super(self), updateTrackingAreas];
            }

            // 先移除自己上次创建的跟踪区域：系统会反复调用 updateTrackingAreas，
            // 只 add 不 remove 会让区域与辅助对象持续累积
            if let Some(old) = self.ivars().tracking_area.borrow_mut().take() {
                self.removeTrackingArea(&old);
            }

            let bounds = self.bounds();
            let options = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::MouseMoved
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            let area: Retained<NSTrackingArea> = unsafe {
                let alloc = NSTrackingArea::alloc();
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    alloc,
                    bounds,
                    options,
                    Some(self),
                    None,
                )
            };
            self.addTrackingArea(&area);
            *self.ivars().tracking_area.borrow_mut() = Some(area);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &objc2_app_kit::NSEvent) {
            let point = unsafe { event.locationInWindow() };
            let point = self.convertPoint_fromView(point, None);
            let over = {
                let panel = self.ivars().panel.borrow();
                panel.hit_rects.iter().any(|h| {
                    matches!(h.target, HitTarget::OpenConfig)
                        && point.x >= h.rect.origin.x
                        && point.x <= h.rect.origin.x + h.rect.size.width
                        && point.y >= h.rect.origin.y
                        && point.y <= h.rect.origin.y + h.rect.size.height
                })
            };
            let changed = {
                let mut panel = self.ivars().panel.borrow_mut();
                if panel.config_hover != over {
                    panel.config_hover = over;
                    true
                } else {
                    false
                }
            };
            if changed {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &objc2_app_kit::NSEvent) {
            let changed = {
                let mut panel = self.ivars().panel.borrow_mut();
                if panel.config_hover {
                    panel.config_hover = false;
                    true
                } else {
                    false
                }
            };
            if changed {
                self.setNeedsDisplay(true);
            }
        }
    }
);

pub struct PanelIvars {
    pub state: SharedState,
    pub panel: RefCell<DetailsPanelState>,
    /// 自己维护的鼠标跟踪区域（更新时只移除这一份，避免重复累积）
    pub tracking_area: RefCell<Option<Retained<NSTrackingArea>>>,
}

impl DetailsPanelView {
    pub fn new(mtm: MainThreadMarker, state: SharedState, panel: DetailsPanelState) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PanelIvars {
            state,
            panel: RefCell::new(panel),
            tracking_area: RefCell::new(None),
        });
        unsafe { msg_send![super(this), initWithFrame: CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(10.0, 10.0))] }
    }

    /// 根据当前 state 重新计算布局并请求重绘；返回新的建议尺寸
    pub fn refresh(&self) -> CGSize {
        let size = {
            let state = self.ivars().state.borrow();
            let size = layout_size(&state);
            let mut panel = self.ivars().panel.borrow_mut();
            panel.size = size;
            size
        };
        self.setFrameSize(size);
        self.setNeedsDisplay(true);
        self.sync_hit_rects();
        size
    }

    /// 按最新状态同步点击区域
    pub fn sync_hit_rects(&self) {
        let state = self.ivars().state.borrow();
        let bounds = self.bounds();
        let hits = {
            let panel = self.ivars().panel.borrow();
            compute_hit_rects(&state, bounds)
        };
        self.ivars().panel.borrow_mut().hit_rects = hits;
    }

    pub fn panel_mut(&self) -> std::cell::RefMut<'_, DetailsPanelState> {
        self.ivars().panel.borrow_mut()
    }

    fn render(&self) {
        let state = self.ivars().state.borrow();
        let bounds = self.bounds();
        let hits = {
            let panel = self.ivars().panel.borrow();
            compute_hit_rects(&state, bounds)
        };
        let mut panel = self.ivars().panel.borrow_mut();
        panel.hit_rects = hits;
        render_panel(&state, &panel, bounds);
    }
}

/// 当前生效页签：platforms 非空时必有值

pub fn selection_of(state: &AppState, selected: Option<Platform>) -> Option<Platform> {
    let platforms = state.config.enabled_platforms();
    if let Some(sel) = selected {
        if platforms.contains(&sel) {
            return Some(sel);
        }
    }
    platforms.first().copied()
}

/// 固定面板宽度：图表模式不低于 288pt 以容纳并排多环；3 个及以上平台启用时加宽以容纳页签与右上角图标
pub fn panel_width(state: &AppState) -> f64 {
    let count = state.config.enabled_platforms().len();
    let base: f64 = match state.config.data_display_mode {
        DataDisplayMode::Chart => 288.0,
        DataDisplayMode::Text => {
            if count > 1 {
                280.0
            } else {
                220.0
            }
        }
    };
    if count >= 3 {
        base.max(316.0)
    } else {
        base
    }
}

// MARK: - 布局常量（与原 SwiftUI 版逐项对齐）

const PAD_H: f64 = 14.0;
const PAD_TOP: f64 = 6.0;
const PAD_BOTTOM: f64 = 10.0;
/// 顶部栏总高：页签行(21) + bottom padding(6) + Divider(1)
const HEADER_H: f64 = 29.0;
/// 内容区起点：PAD_TOP + HEADER_H + VStack spacing(10)
const CONTENT_TOP: f64 = PAD_TOP + HEADER_H + 10.0;
/// 页签/标题行高：12pt 文本行高 15 + 上下 padding 3
const HEADER_ROW_H: f64 = 22.0;
/// 页签区与齿轮顶部：PAD_TOP + (HEADER_ROW_H - 22)/2
const GEAR_SIZE: f64 = 22.0;
const TAB_SPACING: f64 = 8.0;
const TAB_ICON_SPACING: f64 = 4.0;
const DIVIDER_H: f64 = 1.0;
/// 块间垂直间距（VStack spacing 6）
const BLOCK_SPACING: f64 = 6.0;
/// 块内标题与 Grid 间距 3
const BLOCK_INNER_GAP: f64 = 3.0;
/// Grid 行距 2
const GRID_ROW_GAP: f64 = 2.0;

/// 用 sizeWithAttributes 取文本行高（与 SwiftUI Text 高度一致）
fn text_line_height(font: &objc2_app_kit::NSFont) -> f64 {
    let attrs = text_attributes(font, &label_color(), None);
    let s = NSString::from_str("国Ag");
    let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
    size.height
}

fn line_height_for_size(size: f64) -> f64 {
    let font = system_font(size);
    text_line_height(&font)
}

/// 文本块：标题行（13pt）+ Grid 行（12pt）
fn text_block_height(row_count: usize) -> f64 {
    let title_h = line_height_for_size(13.0);
    let row_h = line_height_for_size(12.0);
    title_h + BLOCK_INNER_GAP + row_count as f64 * row_h + (row_count.saturating_sub(1)) as f64 * GRID_ROW_GAP
}

/// 各平台内容区高度（不含 header / 上下 padding）
fn platform_content_height(state: &AppState, platform: Platform) -> f64 {
    let is_chart = state.config.data_display_mode == DataDisplayMode::Chart;
    match (platform, is_chart) {
        (Platform::Zhipu, false) => 2.0 * text_block_height(2) + BLOCK_SPACING + DIVIDER_H + BLOCK_SPACING,
        (Platform::DeepSeek, false) => {
            let extra_row = matches!(&state.deepseek_balance, Some(b) if !b.is_available);
            text_block_height(if extra_row { 3 } else { 2 })
        }
        (Platform::OpenCodeGo, false) => {
            3.0 * text_block_height(2) + 2.0 * (DIVIDER_H + 2.0 * BLOCK_SPACING)
        }
        (Platform::Zhipu, true) => {
            // 卡片：padding-v 8 ×2 + ring 74 + spacing 6 + title(12pt) + spacing 6 + 两行 10.5pt(间距 2)
            8.0 * 2.0 + 74.0 + 6.0 + line_height_for_size(12.0) + 6.0 + 2.0 * line_height_for_size(10.5) + 2.0
        }
        (Platform::DeepSeek, true) => {
            // HStack(donut 84) + spacing 10 + Divider 1 + spacing 10 + 水位条(11pt + 4 + 10)
            84.0_f64.max(2.0 * line_height_for_size(12.0) + 6.0)
                + 10.0
                + DIVIDER_H
                + 10.0
                + line_height_for_size(11.0)
                + 4.0
                + 10.0
        }
        (Platform::OpenCodeGo, true) => {
            // 三环列：ring 64 + spacing 5 + title(11pt) ; + spacing 8 + Divider 1 + spacing 8 + 3 行 11pt (间距 4)
            let col_h = 64.0 + 5.0 + line_height_for_size(11.0);
            col_h + 8.0 + DIVIDER_H + 8.0 + 3.0 * line_height_for_size(11.0) + 2.0 * 4.0
        }
    }
}

fn content_height(state: &AppState) -> f64 {
    let platforms = state.config.enabled_platforms();
    if platforms.is_empty() {
        // 空状态：顶部栏 + 内容区文本（12pt）
        return 70.0;
    }
    let max_content = platforms
        .iter()
        .map(|p| platform_content_height(state, *p))
        .fold(0.0f64, f64::max);
    CONTENT_TOP + max_content + PAD_BOTTOM
}

/// 面板固定尺寸：宽度按 panel_width，高度按内容（各启用平台取最大，对应原版 ZStack 常驻布局）
pub fn layout_size(state: &AppState) -> CGSize {
    CGSize::new(panel_width(state), content_height(state))
}

// MARK: - 文本排版辅助

/// 在指定行盒内绘制文本（top 为行盒顶部，row_h 为行高，垂直居中）
fn draw_line(text: &str, font: Retained<objc2_app_kit::NSFont>, color: &NSColor, x: f64, top: f64, row_h: f64) {
    let attrs = text_attributes(&font, color, None);
    let string = NSString::from_str(text);
    let size: CGSize = unsafe { msg_send![&string, sizeWithAttributes: &*attrs] };
    let point = CGPoint::new(x, top + (row_h - size.height) / 2.0);
    unsafe {
        let _: () = msg_send![&string, drawAtPoint: point, withAttributes: &*attrs];
    }
}

/// 右对齐到 right_edge
fn draw_line_right(text: &str, font: Retained<objc2_app_kit::NSFont>, color: &NSColor, right_edge: f64, top: f64, row_h: f64) {
    let attrs = text_attributes(&font, color, None);
    let string = NSString::from_str(text);
    let size: CGSize = unsafe { msg_send![&string, sizeWithAttributes: &*attrs] };
    let point = CGPoint::new(right_edge - size.width, top + (row_h - size.height) / 2.0);
    unsafe {
        let _: () = msg_send![&string, drawAtPoint: point, withAttributes: &*attrs];
    }
}

/// 水平居中到 center_x
fn draw_line_centered(text: &str, font: Retained<objc2_app_kit::NSFont>, color: &NSColor, center_x: f64, top: f64, row_h: f64) {
    let attrs = text_attributes(&font, color, None);
    let string = NSString::from_str(text);
    let size: CGSize = unsafe { msg_send![&string, sizeWithAttributes: &*attrs] };
    let point = CGPoint::new(center_x - size.width / 2.0, top + (row_h - size.height) / 2.0);
    unsafe {
        let _: () = msg_send![&string, drawAtPoint: point, withAttributes: &*attrs];
    }
}

fn platform_icon_height(platform: Platform) -> f64 {
    match platform {
        Platform::Zhipu => 15.0,
        Platform::OpenCodeGo => 14.0,
        Platform::DeepSeek => 12.0,
    }
}

fn platform_icon_width(platform: Platform) -> f64 {
    let h = platform_icon_height(platform);
    crate::platform_icon::PlatformIcon::default_icon(platform)
        .map(|i| if i.size().height > 0.0 { h * i.size().width / i.size().height } else { h })
        .unwrap_or(0.0)
}

fn draw_platform_icon(platform: Platform, x: f64, center_y: f64) -> f64 {
    let Some(icon) = crate::platform_icon::PlatformIcon::default_icon(platform) else {
        return 0.0;
    };
    let h = platform_icon_height(platform);
    let w = if icon.size().height > 0.0 {
        h * icon.size().width / icon.size().height
    } else {
        h
    };
    let rect = CGRect::new(CGPoint::new(x, center_y - h / 2.0), CGSize::new(w, h));
    icon.drawInRect(rect);
    w
}

// MARK: - 顶部栏

/// 页签/标题行在面板内的垂直范围：PAD_TOP .. PAD_TOP + 21
fn header_row_rect() -> (f64, f64) {
    (PAD_TOP, HEADER_ROW_H)
}

/// 绘制页签，返回 (内容宽, 命中框)
fn draw_tab(platform: &Platform, selected: bool, x: f64, row_top: f64, row_h: f64) -> (f64, CGRect) {
    let label = platform.display_name();
    let font = if selected {
        system_font_weight(12.0, unsafe { NSFontWeightSemibold })
    } else {
        system_font_weight(12.0, unsafe { NSFontWeightRegular })
    };
    let color = if selected { label_color() } else { secondary_label_color() };
    let attrs = text_attributes(&font, &color, None);
    let s = NSString::from_str(label);
    let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
    let icon_w = platform_icon_width(*platform);
    let has_icon = icon_w > 0.0;
    let spacing = if has_icon { TAB_ICON_SPACING } else { 0.0 };
    let content_w = icon_w + spacing + size.width;
    let text_top = row_top + 3.0; // vertical padding 3
    let text_row_h = row_h - 6.0;
    if has_icon {
        draw_platform_icon(*platform, x, row_top + row_h / 2.0);
    }
    let text_x = x + icon_w + spacing;
    let point = CGPoint::new(text_x, text_top + (text_row_h - size.height) / 2.0);
    unsafe {
        let _: () = msg_send![&s, drawAtPoint: point, withAttributes: &*attrs];
    }
    // 下划线：与页签等宽、2pt 高、距页签底部 +6
    if selected {
        let underline = CGRect::new(
            CGPoint::new(x, row_top + row_h + 6.0 - 2.0 - 0.5),
            CGSize::new(content_w, 2.0),
        );
        fill_rounded_rect(underline, 1.0, &accent_color());
    }
    let hit = CGRect::new(CGPoint::new(x, row_top), CGSize::new(content_w, row_h));
    (content_w, hit)
}

fn draw_platform_title(platform: &Platform, x: f64, row_top: f64, row_h: f64) {
    let text_top = row_top + 3.0;
    let text_row_h = row_h - 6.0;
    let font = system_font_weight(12.0, unsafe { NSFontWeightSemibold });
    let icon_w = platform_icon_width(*platform);
    let has_icon = icon_w > 0.0;
    let spacing = if has_icon { TAB_ICON_SPACING } else { 0.0 };
    if has_icon {
        draw_platform_icon(*platform, x, row_top + row_h / 2.0);
    }
    draw_line(
        platform.display_name(),
        font,
        &label_color(),
        x + icon_w + spacing,
        text_top,
        text_row_h,
    );
}

/// 绘制齿轮图标（SF Symbol gearshape，13pt medium）
fn draw_gear(rect: CGRect, hovered: bool) {
    let Some(base_image) = (unsafe {
        NSImage::imageWithSystemSymbolName_accessibilityDescription(ns_string!("gearshape"), None)
    }) else {
        return;
    };
    let config = unsafe {
        objc2_app_kit::NSImageSymbolConfiguration::configurationWithPointSize_weight(
            13.0,
            unsafe { objc2_app_kit::NSFontWeightMedium },
        )
    };
    let image = unsafe { base_image.imageWithSymbolConfiguration(&config) }.unwrap_or(base_image);
    let size = image.size();
    let draw_rect = CGRect::new(
        CGPoint::new(
            rect.origin.x + (rect.size.width - size.width) / 2.0,
            rect.origin.y + (rect.size.height - size.height) / 2.0,
        ),
        size,
    );
    // 用目标颜色着色（SF Symbol template 绘制时按当前颜色？通过 NSImage 的 tint 更简单：直接用 symbol 图 + 设置 contentTintColor 不可用，改用 CG 绘制后用 source-in 着色）
    let color = if hovered { label_color() } else { secondary_label_color() };
    draw_tinted_image(&image, draw_rect, &color);
}

/// 用指定颜色绘制单色 SF Symbol 图像（CGImage 作为蒙版，SourceIn 着色）
fn draw_tinted_image(image: &NSImage, rect: CGRect, color: &NSColor) {
    let Some(ctx) = objc2_app_kit::NSGraphicsContext::currentContext() else { return };
    let cg = ctx.CGContext();
    unsafe {
        objc2_core_graphics::CGContext::save_g_state(Some(&cg));
        let cg_img: *mut objc2_core_graphics::CGImage = msg_send![
            image,
            CGImageForProposedRect: std::ptr::null_mut::<CGRect>(),
            context: std::ptr::null_mut::<objc2_app_kit::NSGraphicsContext>(),
            hints: std::ptr::null_mut::<objc2_foundation::NSDictionary<objc2_app_kit::NSImageHintKey, AnyObject>>()
        ];
        if !cg_img.is_null() {
            let img_ref = &*cg_img;
            objc2_core_graphics::CGContext::clip_to_mask(Some(&cg), rect, Some(img_ref));
        } else {
            // 无蒙版时退化为直接绘制
            image.drawInRect(rect);
            objc2_core_graphics::CGContext::restore_g_state(Some(&cg));
            return;
        }
        objc2_core_graphics::CGContext::set_fill_color_with_color(Some(&cg), Some(&color.CGColor()));
        objc2_core_graphics::CGContext::fill_rect(Some(&cg), rect);
        objc2_core_graphics::CGContext::restore_g_state(Some(&cg));
    }
}

/// 顶部栏完整绘制，并收集命中区域
fn draw_header(
    state: &AppState,
    panel: &DetailsPanelState,
    width: f64,
    hit_rects: &mut Vec<HitRect>,
) {
    let platforms = state.config.enabled_platforms();
    let selection = selection_of(state, panel.selected_platform);
    let (row_top, row_h) = header_row_rect();
    let mut x = PAD_H;
    if platforms.len() > 1 {
        for platform in &platforms {
            let selected = Some(*platform) == selection;
            let (tab_w, hit) = draw_tab(platform, selected, x, row_top, row_h);
            hit_rects.push(HitRect {
                rect: hit,
                target: HitTarget::Tab(*platform),
            });
            x += tab_w + TAB_SPACING;
        }
    } else if let Some(platform) = platforms.first() {
        draw_platform_title(platform, x, row_top, row_h);
    } else {
        let text_top = row_top + 3.0;
        draw_line(
            "T·量",
            system_font_weight(12.0, unsafe { NSFontWeightSemibold }),
            &label_color(),
            x,
            text_top,
            row_h - 6.0,
        );
    }

    // 右上角齿轮按钮：22x22，垂直居中于页签行
    let gear_rect = CGRect::new(
        CGPoint::new(width - PAD_H - GEAR_SIZE, PAD_TOP + (row_h - GEAR_SIZE) / 2.0),
        CGSize::new(GEAR_SIZE, GEAR_SIZE),
    );
    if panel.config_hover {
        let bg = crate::drawing::primary_with_opacity(0.1);
        fill_rounded_rect(gear_rect, 5.0, &bg);
    }
    draw_gear(gear_rect, panel.config_hover);
    hit_rects.push(HitRect {
        rect: gear_rect,
        target: HitTarget::OpenConfig,
    });

    // 底部分割线：PAD_TOP + HEADER_ROW_H + 6
    let divider_y = PAD_TOP + HEADER_ROW_H + 6.0;
    fill_rect(
        CGRect::new(CGPoint::new(PAD_H, divider_y), CGSize::new(width - PAD_H * 2.0, DIVIDER_H)),
        &separator_color(),
    );
}

fn compute_hit_rects(state: &AppState, bounds: CGRect) -> Vec<HitRect> {
    let width = bounds.size.width;
    let platforms = state.config.enabled_platforms();
    let (row_top, row_h) = header_row_rect();
    let mut hit_rects = Vec::new();
    let mut x = PAD_H;
    if platforms.len() > 1 {
        for platform in &platforms {
            let label_w = {
                let font = system_font_weight(12.0, unsafe { NSFontWeightRegular });
                let attrs = text_attributes(&font, &label_color(), None);
                let s = NSString::from_str(platform.display_name());
                let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
                size.width
            };
            let icon_w = platform_icon_width(*platform);
            let spacing = if icon_w > 0.0 { TAB_ICON_SPACING } else { 0.0 };
            let tab_w = icon_w + spacing + label_w;
            hit_rects.push(HitRect {
                rect: CGRect::new(CGPoint::new(x, row_top), CGSize::new(tab_w, row_h)),
                target: HitTarget::Tab(*platform),
            });
            x += tab_w + TAB_SPACING;
        }
    }
    hit_rects.push(HitRect {
        rect: CGRect::new(
            CGPoint::new(width - PAD_H - GEAR_SIZE, PAD_TOP + (row_h - GEAR_SIZE) / 2.0),
            CGSize::new(GEAR_SIZE, GEAR_SIZE),
        ),
        target: HitTarget::OpenConfig,
    });
    hit_rects
}

fn render_panel(state: &AppState, panel: &DetailsPanelState, bounds: CGRect) {
    let width = bounds.size.width;
    let platforms = state.config.enabled_platforms();
    let content_x = PAD_H;
    let content_w = width - PAD_H * 2.0;
    let selection = selection_of(state, panel.selected_platform);

    let mut hit_rects = Vec::new();
    draw_header(state, panel, width, &mut hit_rects);

    if platforms.is_empty() {
        let font = system_font(12.0);
        let row_h = text_line_height(&font);
        draw_line(
            "没有启用的平台",
            font,
            &secondary_label_color(),
            content_x,
            CONTENT_TOP,
            row_h,
        );
    } else if let Some(selected) = selection {
        match state.config.data_display_mode {
            DataDisplayMode::Text => draw_text_content(state, selected, content_x, CONTENT_TOP, content_w),
            DataDisplayMode::Chart => draw_chart_content(state, selected, content_x, CONTENT_TOP, content_w),
        }
    }
}

fn draw_text_content(state: &AppState, platform: Platform, x: f64, top: f64, width: f64) {
    match platform {
        Platform::Zhipu => {
            let summary = state.zhipu_usage.as_ref();
            let mut y = top;
            draw_quota_block(
                "5小时额度",
                summary.and_then(|u| u.five_hour.as_ref()),
                state,
                UsageSummary::FIVE_HOUR_WINDOW_MINUTES,
                x,
                y,
                width,
            );
            y += text_block_height(2) + BLOCK_SPACING;
            draw_divider(x, y, width);
            y += DIVIDER_H + BLOCK_SPACING;
            draw_quota_block(
                "周额度",
                summary.and_then(|u| u.weekly.as_ref()),
                state,
                UsageSummary::WEEKLY_WINDOW_MINUTES,
                x,
                y,
                width,
            );
        }
        Platform::DeepSeek => {
            draw_balance_block(state, x, top, width);
        }
        Platform::OpenCodeGo => {
            let summary = state.opencode_go_usage.as_ref();
            let rows: [(&str, Option<&crate::models::OpenCodeGoWindowDetail>, f64); 3] = [
                ("5小时额度", summary.and_then(|s| s.rolling.as_ref()), OpenCodeGoSummary::ROLLING_WINDOW_MINUTES),
                ("周额度", summary.and_then(|s| s.weekly.as_ref()), OpenCodeGoSummary::WEEKLY_WINDOW_MINUTES),
                ("月额度", summary.and_then(|s| s.monthly.as_ref()), OpenCodeGoSummary::MONTHLY_WINDOW_MINUTES),
            ];
            let mut y = top;
            for (i, (title, window, window_minutes)) in rows.iter().enumerate() {
                if i > 0 {
                    draw_divider(x, y, width);
                    y += DIVIDER_H + BLOCK_SPACING;
                }
                draw_opencode_go_block(title, *window, state, *window_minutes, x, y, width);
                y += text_block_height(2) + BLOCK_SPACING;
            }
        }
    }
}

fn draw_divider(x: f64, y: f64, width: f64) {
    fill_rect(CGRect::new(CGPoint::new(x, y), CGSize::new(width, DIVIDER_H)), &separator_color());
}

fn draw_text_block_rows(
    title: &str,
    percent_text: &str,
    percent_color: &NSColor,
    rows: &[(&str, String, &NSColor)],
    x: f64,
    top: f64,
    width: f64,
) {
    let title_h = line_height_for_size(13.0);
    let row_h = line_height_for_size(12.0);
    draw_line(title, semibold(13.0), &label_color(), x, top, title_h);
    draw_line_right(
        percent_text,
        rounded_font(13.0, unsafe { NSFontWeightSemibold }),
        percent_color,
        x + width,
        top,
        title_h,
    );
    // Grid：两列自身内容宽度、左对齐；第 2 列右对齐于该列右缘（非面板右缘）
    let label_font = system_font(12.0);
    let value_font = mono_digit_font(12.0, unsafe { NSFontWeightRegular });
    let mut col1_w = 0.0f64;
    let mut col2_w = 0.0f64;
    for (label, value, _) in rows {
        col1_w = col1_w.max(text_width(label, &label_font));
        col2_w = col2_w.max(text_width(value, &value_font));
    }
    let col2_left = x + col1_w + 10.0;
    let col2_right = col2_left + col2_w;
    let mut y = top + title_h + BLOCK_INNER_GAP;
    for (label, value, value_color) in rows {
        draw_line(label, system_font(12.0), &secondary_label_color(), x, y, row_h);
        draw_line_right(
            value,
            mono_digit_font(12.0, unsafe { NSFontWeightRegular }),
            value_color,
            col2_right,
            y,
            row_h,
        );
        y += row_h + GRID_ROW_GAP;
    }
}

fn text_width(text: &str, font: &objc2_app_kit::NSFont) -> f64 {
    let attrs = text_attributes(font, &label_color(), None);
    let s = NSString::from_str(text);
    let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
    size.width
}

fn draw_quota_block(
    title: &str,
    detail: Option<&QuotaDetail>,
    state: &AppState,
    window_minutes: f64,
    x: f64,
    y: f64,
    width: f64,
) {
    let percent_text = detail
        .map(|d| format!("{}%", d.display_percent(state.config.usage_display_scheme)))
        .unwrap_or_else(|| "--%".to_string());
    let color = ns_color_for_scheme(usage_color(
        detail,
        state.config.color_display_scheme,
        window_minutes,
        Utc::now(),
    ));
    let points = match detail {
        Some(d) => format!(
            "{} / {}",
            format_thousands(d.current_value),
            format_thousands(d.usage)
        ),
        None => "--".to_string(),
    };
    let reset = reset_date_time(detail.and_then(|d| d.next_reset_time));
    let label = label_color();
    draw_text_block_rows(
        title,
        &percent_text,
        &color,
        &[
            ("积分", points, &label),
            ("重置", reset, &label),
        ],
        x,
        y,
        width,
    );
}

fn draw_balance_block(state: &AppState, x: f64, y: f64, width: f64) {
    let balance = state.deepseek_balance.as_ref();
    let text = balance
        .map(|b| b.display_text())
        .unwrap_or_else(|| "¥--".to_string());
    let color = ns_color_for_scheme(balance_color(
        balance,
        state.config.deepseek.low_balance_threshold,
    ));
    let granted = balance
        .map(|b| crate::models::format_amount(b.granted))
        .unwrap_or_else(|| "--".to_string());
    let topped = balance
        .map(|b| crate::models::format_amount(b.topped_up))
        .unwrap_or_else(|| "--".to_string());
    let label = label_color();
    let mut rows: Vec<(&str, String, &NSColor)> = vec![
        ("赠送", granted, &label),
        ("充值", topped, &label),
    ];
    let unavailable = matches!(balance, Some(b) if !b.is_available);
    let red = red_color();
    if unavailable {
        rows.push(("状态", "不可用".to_string(), &red));
    }
    draw_text_block_rows("余额", &text, &color, &rows, x, y, width);
}

fn draw_opencode_go_block(
    title: &str,
    window: Option<&crate::models::OpenCodeGoWindowDetail>,
    state: &AppState,
    window_minutes: f64,
    x: f64,
    y: f64,
    width: f64,
) {
    let percent_text = window
        .map(|w| w.percent_text(state.config.usage_display_scheme))
        .unwrap_or_else(|| "--%".to_string());
    let color = ns_color_for_scheme(window_color(
        window,
        state.config.color_display_scheme,
        window_minutes,
        Utc::now(),
    ));
    let status_text = window
        .map(|w| w.status_text())
        .unwrap_or_else(|| "--".to_string());
    let orange = orange_color();
    let status_color = match window.and_then(|w| w.status.as_deref()) {
        Some("ok") | None => label_color(),
        _ => orange,
    };
    let reset = reset_date_time(window.and_then(|w| w.next_reset_time));
    let label = label_color();
    draw_text_block_rows(
        title,
        &percent_text,
        &color,
        &[
            ("状态", status_text, &status_color),
            ("重置", reset, &label),
        ],
        x,
        y,
        width,
    );
}

// MARK: - 图表模式内容绘制

fn draw_chart_content(state: &AppState, platform: Platform, x: f64, top: f64, width: f64) {
    match platform {
        Platform::Zhipu => draw_zhipu_chart(state, x, top, width),
        Platform::DeepSeek => draw_deepseek_chart(state, x, top, width),
        Platform::OpenCodeGo => draw_opencode_go_chart(state, x, top, width),
    }
}

/// 通用配额环形仪表盘（SwiftUI QuotaRingGauge 对应）
fn draw_quota_ring(
    center: CGPoint,
    diameter: f64,
    line_width: f64,
    progress: f64,
    percent_text: &str,
    sub_label: &str,
    color: &NSColor,
    time_marker: Option<f64>,
    value_font_size: f64,
    sub_font_size: f64,
) {
    let ring_d = diameter - line_width;
    let rect = CGRect::new(
        CGPoint::new(center.x - ring_d / 2.0, center.y - ring_d / 2.0),
        CGSize::new(ring_d, ring_d),
    );
    let track_color = crate::drawing::primary_with_opacity(0.13);
    stroke_arc_trim(rect, 0.0, 1.0, &track_color, line_width, false);
    let clamped = progress.clamp(0.0, 1.0);
    if clamped > 0.0 {
        stroke_arc_trim(rect, 0.0, clamped, color, line_width, true);
    }
    if let Some(marker) = time_marker {
        // 时间刻度：2pt 宽胶囊（lineWidth+3 高），从 12 点顺时针旋转 marker*360°
        let marker_len = line_width + 3.0;
        let radius = ring_d / 2.0;
        let deg = marker.clamp(0.0, 1.0) * 360.0;
        let theta = (-90.0f64 + deg).to_radians();
        let half_w = 1.0f64;
        let dx = theta.cos();
        let dy = theta.sin();
        let (px, py) = (center.x + radius * dx, center.y + radius * dy);
        // 胶囊方向沿半径
        let marker_color = crate::drawing::primary_with_opacity(0.85);
        marker_color.setFill();
        let path = NSBezierPath::bezierPath();
        let r0 = -marker_len / 2.0;
        let r1 = marker_len / 2.0;
        let p1 = CGPoint::new(px + r0 * dx - half_w * dy, py + r0 * dy + half_w * dx);
        let p2 = CGPoint::new(px + r1 * dx - half_w * dy, py + r1 * dy + half_w * dx);
        let p3 = CGPoint::new(px + r1 * dx + half_w * dy, py + r1 * dy - half_w * dx);
        let p4 = CGPoint::new(px + r0 * dx + half_w * dy, py + r0 * dy - half_w * dx);
        path.moveToPoint(p1);
        path.lineToPoint(p2);
        path.lineToPoint(p3);
        path.lineToPoint(p4);
        path.closePath();
        path.fill();
    }
    // 环内文字：VStack(spacing: 0) 百分比 + 副标签，整体居中
    let text_w = diameter - line_width * 2.0 - 6.0;
    let value_font = rounded_font(value_font_size, unsafe { NSFontWeightSemibold });
    let sub_font = system_font(sub_font_size);
    let value_h = text_line_height(&value_font);
    let sub_h = text_line_height(&sub_font);
    let total_h = value_h + sub_h;
    let start_y = center.y - total_h / 2.0;
    draw_line_centered(percent_text, value_font, color, center.x, start_y, value_h);
    draw_line_centered(sub_label, sub_font, &secondary_label_color(), center.x, start_y + value_h, sub_h);
    let _ = text_w;
}

fn draw_ring_card_background(rect: CGRect) {
    let bg = crate::drawing::primary_with_opacity(0.05);
    fill_rounded_rect(rect, 8.0, &bg);
}

fn draw_zhipu_chart(state: &AppState, x: f64, top: f64, width: f64) {
    let gap = 8.0;
    let card_w = (width - gap) / 2.0;
    let card_h = platform_content_height(state, Platform::Zhipu);
    let usage = state.zhipu_usage.as_ref();
    let cards: [(&str, Option<&QuotaDetail>, f64); 2] = [
        ("5小时额度", usage.and_then(|u| u.five_hour.as_ref()), UsageSummary::FIVE_HOUR_WINDOW_MINUTES),
        ("周额度", usage.and_then(|u| u.weekly.as_ref()), UsageSummary::WEEKLY_WINDOW_MINUTES),
    ];
    let title_h = line_height_for_size(12.0);
    let small_h = line_height_for_size(10.5);
    for (i, (title, detail, window_minutes)) in cards.iter().enumerate() {
        let card_x = x + i as f64 * (card_w + gap);
        let card_rect = CGRect::new(CGPoint::new(card_x, top), CGSize::new(card_w, card_h));
        draw_ring_card_background(card_rect);
        let center_x = card_x + card_w / 2.0;
        let ring_center = CGPoint::new(center_x, top + 8.0 + 37.0);
        let percent_text = detail
            .map(|d| format!("{}%", d.display_percent(state.config.usage_display_scheme)))
            .unwrap_or_else(|| "--%".to_string());
        let progress = detail
            .map(|d| d.display_percent(state.config.usage_display_scheme) as f64 / 100.0)
            .unwrap_or(0.0);
        let sub_label = match state.config.usage_display_scheme {
            crate::config::UsageDisplayScheme::Used => "已用",
            crate::config::UsageDisplayScheme::Remaining => "剩余",
        };
        let color = ns_color_for_scheme(usage_color(
            *detail,
            state.config.color_display_scheme,
            *window_minutes,
            Utc::now(),
        ));
        let time_marker = if state.config.color_display_scheme == crate::config::ColorDisplayScheme::Progress {
            detail.and_then(|d| {
                window_elapsed_fraction(d.next_reset_time, *window_minutes, Utc::now()).map(|elapsed| {
                    match state.config.usage_display_scheme {
                        crate::config::UsageDisplayScheme::Used => elapsed,
                        crate::config::UsageDisplayScheme::Remaining => 1.0 - elapsed,
                    }
                })
            })
        } else {
            None
        };
        draw_quota_ring(ring_center, 74.0, 7.0, progress, &percent_text, sub_label, &color, time_marker, 15.0, 9.0);
        // 标题
        let title_top = top + 8.0 + 74.0 + 6.0;
        draw_line_centered(title, semibold(12.0), &label_color(), center_x, title_top, title_h);
        // 积分 / 重置
        let points = match detail {
            Some(d) => format!("积分 {}/{}", format_thousands(d.current_value), format_thousands(d.usage)),
            None => "积分 --".to_string(),
        };
        let reset = format!("重置 {}", short_reset_date_time(detail.and_then(|d| d.next_reset_time)));
        let points_top = title_top + title_h + 6.0;
        draw_line_centered(&points, mono_digit_font(10.5, unsafe { NSFontWeightRegular }), &secondary_label_color(), center_x, points_top, small_h);
        let reset_top = points_top + small_h + 2.0;
        draw_line_centered(&reset, mono_digit_font(10.5, unsafe { NSFontWeightRegular }), &secondary_label_color(), center_x, reset_top, small_h);
    }
}

fn draw_deepseek_chart(state: &AppState, x: f64, top: f64, width: f64) {
    let balance = state.deepseek_balance.as_ref();
    let threshold = state.config.deepseek.low_balance_threshold;
    let donut_d = 84.0;
    let donut_center = CGPoint::new(x + donut_d / 2.0, top + donut_d / 2.0);
    draw_balance_donut(donut_center, donut_d, 8.5, balance, threshold);

    // 图例（右侧 VStack(alignment:.leading, spacing:6)）
    let legend_x = x + donut_d + 14.0;
    let legend_w = width - donut_d - 14.0;
    let row_h = line_height_for_size(12.0);
    let topped_up_color = unsafe { NSColor::systemIndigoColor() };
    let granted_color = unsafe { NSColor::systemMintColor() };
    let legend_top = top + (donut_d - (2.0 * row_h + 6.0)) / 2.0;
    let rows: [(&str, &NSColor, String); 2] = [
        (
            "充值",
            &topped_up_color,
            balance
                .map(|b| crate::models::format_amount(b.topped_up))
                .unwrap_or_else(|| "--".to_string()),
        ),
        (
            "赠送",
            &granted_color,
            balance
                .map(|b| crate::models::format_amount(b.granted))
                .unwrap_or_else(|| "--".to_string()),
        ),
    ];
    for (i, (label, color, value)) in rows.iter().enumerate() {
        let row_top = legend_top + i as f64 * (row_h + 6.0);
        let dot = CGRect::new(
            CGPoint::new(legend_x, row_top + (row_h - 7.0) / 2.0),
            CGSize::new(7.0, 7.0),
        );
        fill_oval(dot, color);
        draw_line(label, system_font(12.0), &secondary_label_color(), legend_x + 13.0, row_top, row_h);
        draw_line_right(
            value,
            medium(12.0),
            &label_color(),
            legend_x + legend_w,
            row_top,
            row_h,
        );
    }
    // 不可用状态行（11pt + 三角形图标）
    if matches!(balance, Some(b) if !b.is_available) {
        let status_top = legend_top + 2.0 * (row_h + 6.0);
        let status_h = line_height_for_size(11.0);
        let red = red_color();
        // 简单绘制：图标（用 exclamationmark.triangle.fill 10pt）+ 文本
        if let Some(base) = unsafe {
            NSImage::imageWithSystemSymbolName_accessibilityDescription(
                ns_string!("exclamationmark.triangle.fill"),
                None,
            )
        } {
            let config = unsafe {
                objc2_app_kit::NSImageSymbolConfiguration::configurationWithPointSize_weight(
                    10.0,
                    unsafe { objc2_app_kit::NSFontWeightRegular },
                )
            };
            if let Some(img) = unsafe { base.imageWithSymbolConfiguration(&config) } {
                let size = img.size();
                let icon_rect = CGRect::new(
                    CGPoint::new(legend_x, status_top + (status_h - size.height) / 2.0),
                    size,
                );
                draw_tinted_image(&img, icon_rect, &red);
                draw_line("状态：不可用", medium(11.0), &red, legend_x + size.width + 4.0, status_top, status_h);
            }
        }
    }

    // 分隔线 + 低余额水位条
    let mut y = top + donut_d + 10.0;
    draw_divider(x, y, width);
    y += DIVIDER_H + 10.0;
    let bar_title_h = line_height_for_size(11.0);
    let color = ns_color_for_scheme(balance_color(balance, threshold));
    draw_line("低余额水位", system_font(11.0), &secondary_label_color(), x, y, bar_title_h);
    let band_text = match balance {
        Some(b) if b.total >= 0.0 => match b.color_band(threshold) {
            crate::models::BalanceColorBand::Low => "低余额",
            crate::models::BalanceColorBand::Nearing => "注意",
            crate::models::BalanceColorBand::Plenty => "充裕",
        },
        _ => "暂无数据",
    };
    let threshold_text = {
        let symbol = balance.map(|b| b.currency_symbol()).unwrap_or("¥");
        let amount = crate::models::format_amount(threshold);
        if symbol.is_empty() {
            format!("{} {}", balance.map(|b| b.currency.as_str()).unwrap_or(""), amount)
        } else {
            format!("{symbol}{amount}")
        }
    };
    // 右侧：状态（medium, color）+ 4pt + "· 阈值 ¥10.00"（monospacedDigit, secondary）
    let suffix_text = format!("· 阈值 {threshold_text}");
    let suffix_attrs = text_attributes(&mono_digit_font(11.0, unsafe { NSFontWeightRegular }), &secondary_label_color(), None);
    let suffix_str = NSString::from_str(&suffix_text);
    let suffix_size: CGSize = unsafe { msg_send![&suffix_str, sizeWithAttributes: &*suffix_attrs] };
    let band_attrs = text_attributes(&medium(11.0), &color, None);
    let band_str = NSString::from_str(band_text);
    let band_size: CGSize = unsafe { msg_send![&band_str, sizeWithAttributes: &*band_attrs] };
    let right_edge = x + width;
    let suffix_x = right_edge - suffix_size.width;
    let band_x = suffix_x - 4.0 - band_size.width;
    draw_line(band_text, medium(11.0), &color, band_x, y, bar_title_h);
    draw_line_right(&suffix_text, mono_digit_font(11.0, unsafe { NSFontWeightRegular }), &secondary_label_color(), right_edge, y, bar_title_h);
    // 水位条 track：高 10，胶囊 6 高垂直居中，刻度 1×10 位于 x=25%/75%
    let track_top = y + bar_title_h + 4.0;
    let track_h = 10.0;
    let capsule_y = track_top + (track_h - 6.0) / 2.0;
    let track_rect = CGRect::new(CGPoint::new(x, capsule_y), CGSize::new(width, 6.0));
    let track_bg = crate::drawing::primary_with_opacity(0.13);
    fill_rounded_rect(track_rect, 3.0, &track_bg);
    let fill_fraction = match balance {
        Some(b) if b.total > 0.0 => {
            if threshold <= 0.0 {
                1.0
            } else {
                (b.total / (threshold * 4.0)).min(1.0)
            }
        }
        _ => 0.0,
    };
    if fill_fraction > 0.0 {
        let fill_w = (width * fill_fraction).max(6.0);
        let fill_rect_ = CGRect::new(CGPoint::new(x, capsule_y), CGSize::new(fill_w, 6.0));
        fill_rounded_rect(fill_rect_, 3.0, &color);
    }
    if threshold > 0.0 {
        let tick_color = crate::drawing::primary_with_opacity(0.35);
        fill_rect(CGRect::new(CGPoint::new(x + width * 0.25, track_top), CGSize::new(1.0, track_h)), &tick_color);
        fill_rect(CGRect::new(CGPoint::new(x + width * 0.75, track_top), CGSize::new(1.0, track_h)), &tick_color);
    }
}

/// DeepSeek 余额构成环形图：按充值/赠送比例分段，中心展示总余额与低余额配色
fn draw_balance_donut(
    center: CGPoint,
    diameter: f64,
    line_width: f64,
    balance: Option<&BalanceSummary>,
    threshold: f64,
) {
    let ring_d = diameter - line_width;
    let rect = CGRect::new(
        CGPoint::new(center.x - ring_d / 2.0, center.y - ring_d / 2.0),
        CGSize::new(ring_d, ring_d),
    );
    let track_color = crate::drawing::primary_with_opacity(0.13);
    stroke_arc_trim(rect, 0.0, 1.0, &track_color, line_width, false);
    let topped_up = balance.map(|b| b.topped_up.max(0.0)).unwrap_or(0.0);
    let granted = balance.map(|b| b.granted.max(0.0)).unwrap_or(0.0);
    let sum = topped_up + granted;
    let topped_up_color = unsafe { NSColor::systemIndigoColor() };
    let granted_color = unsafe { NSColor::systemMintColor() };
    if sum > 0.0 {
        if topped_up > 0.0 && granted > 0.0 {
            let topped_up_frac = topped_up / sum;
            let granted_frac = granted / sum;
            let gap = 0.012f64.min(topped_up_frac.min(granted_frac) * 0.25);
            stroke_arc_trim(rect, gap / 2.0, (topped_up_frac - gap / 2.0).max(gap / 2.0), &topped_up_color, line_width, false);
            stroke_arc_trim(rect, topped_up_frac + gap / 2.0, (1.0 - gap / 2.0).max(topped_up_frac + gap / 2.0), &granted_color, line_width, false);
        } else if topped_up > 0.0 {
            stroke_arc_trim(rect, 0.0, 1.0, &topped_up_color, line_width, false);
        } else if granted > 0.0 {
            stroke_arc_trim(rect, 0.0, 1.0, &granted_color, line_width, false);
        }
    }
    // 中心文字：VStack(spacing 1) { "余额" 9pt secondary ; 金额 13 semibold rounded 配色 }
    let label_h = line_height_for_size(9.0);
    let value_font = rounded_font(13.0, unsafe { NSFontWeightSemibold });
    let value_h = text_line_height(&value_font);
    let total_h = label_h + 1.0 + value_h;
    let start_y = center.y - total_h / 2.0;
    draw_line_centered("余额", system_font(9.0), &secondary_label_color(), center.x, start_y, label_h);
    let value_text = balance.map(|b| b.display_text()).unwrap_or_else(|| "¥--".to_string());
    let value_color = ns_color_for_scheme(balance_color(balance, threshold));
    draw_line_centered(&value_text, value_font, &value_color, center.x, start_y + label_h + 1.0, value_h);
}

fn draw_opencode_go_chart(state: &AppState, x: f64, top: f64, width: f64) {
    let summary = state.opencode_go_usage.as_ref();
    let gap = 8.0;
    let col_w = (width - gap * 2.0) / 3.0;
    let title_h = line_height_for_size(11.0);
    let rings: [(&str, Option<&crate::models::OpenCodeGoWindowDetail>, f64); 3] = [
        ("5小时", summary.and_then(|s| s.rolling.as_ref()), OpenCodeGoSummary::ROLLING_WINDOW_MINUTES),
        ("周额度", summary.and_then(|s| s.weekly.as_ref()), OpenCodeGoSummary::WEEKLY_WINDOW_MINUTES),
        ("月额度", summary.and_then(|s| s.monthly.as_ref()), OpenCodeGoSummary::MONTHLY_WINDOW_MINUTES),
    ];
    for (i, (title, window, window_minutes)) in rings.iter().enumerate() {
        let col_x = x + i as f64 * (col_w + gap);
        let center = CGPoint::new(col_x + col_w / 2.0, top + 32.0);
        let percent_text = window
            .map(|w| w.percent_text(state.config.usage_display_scheme))
            .unwrap_or_else(|| "--%".to_string());
        let progress = match (window, state.config.usage_display_scheme) {
            (Some(w), crate::config::UsageDisplayScheme::Used) => w.percent.unwrap_or(0.0) / 100.0,
            (Some(w), crate::config::UsageDisplayScheme::Remaining) => (100.0 - w.percent.unwrap_or(0.0)).max(0.0) / 100.0,
            (None, _) => 0.0,
        };
        let sub_label = match state.config.usage_display_scheme {
            crate::config::UsageDisplayScheme::Used => "已用",
            crate::config::UsageDisplayScheme::Remaining => "剩余",
        };
        let color = ns_color_for_scheme(window_color(
            *window,
            state.config.color_display_scheme,
            *window_minutes,
            Utc::now(),
        ));
        let time_marker = if state.config.color_display_scheme == crate::config::ColorDisplayScheme::Progress
            && window.and_then(|w| w.percent).is_some()
        {
            window.and_then(|w| {
                window_elapsed_fraction(w.next_reset_time, *window_minutes, Utc::now()).map(|elapsed| {
                    match state.config.usage_display_scheme {
                        crate::config::UsageDisplayScheme::Used => elapsed,
                        crate::config::UsageDisplayScheme::Remaining => 1.0 - elapsed,
                    }
                })
            })
        } else {
            None
        };
        draw_quota_ring(center, 64.0, 6.0, progress, &percent_text, sub_label, &color, time_marker, 13.0, 8.5);
        // 标题：ring 底 + 5
        let title_top = top + 64.0 + 5.0;
        draw_line_centered(title, semibold(11.0), &label_color(), col_x + col_w / 2.0, title_top, title_h);
    }
    // 分隔线：col_h + 8
    let col_h = 64.0 + 5.0 + title_h;
    let mut y = top + col_h + 8.0;
    draw_divider(x, y, width);
    y += DIVIDER_H + 8.0;
    // 明细 Grid：列 1 宽 = 最大标题宽；列间距 8；行距 4
    let labels = ["5小时", "周额度", "月额度"];
    let label_font = system_font(11.0);
    let mut col1_w = 0.0f64;
    for l in labels {
        let attrs = text_attributes(&label_font, &secondary_label_color(), None);
        let s = NSString::from_str(l);
        let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
        col1_w = col1_w.max(size.width);
    }
    let x2 = x + col1_w + 8.0;
    for (i, (title, window, _)) in rings.iter().enumerate() {
        if i > 0 {
            y += 4.0;
        }
        draw_line(title, system_font(11.0), &secondary_label_color(), x, y, title_h);
        let status_text = window.map(|w| w.status_text()).unwrap_or_else(|| "--".to_string());
        let orange = orange_color();
        let status_color = match window.and_then(|w| w.status.as_deref()) {
            Some("ok") | None => label_color(),
            _ => orange,
        };
        draw_line(&status_text, system_font(11.0), &status_color, x2, y, title_h);
        draw_line_right(
            &reset_date_time(window.and_then(|w| w.next_reset_time)),
            mono_digit_font(11.0, unsafe { NSFontWeightRegular }),
            &secondary_label_color(),
            x + width,
            y,
            title_h,
        );
        y += title_h;
    }
}
