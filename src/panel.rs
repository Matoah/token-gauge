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
                    let mut panel = ivars.panel.borrow_mut();
                    if let Some(mut cb) = panel.on_open_config.take() {
                        cb();
                        panel.on_open_config = Some(cb);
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
}

impl DetailsPanelView {
    pub fn new(mtm: MainThreadMarker, state: SharedState, panel: DetailsPanelState) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PanelIvars {
            state,
            panel: RefCell::new(panel),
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
        let hits = render_and_collect_hits(&state, &self.ivars().panel.borrow(), bounds);
        self.ivars().panel.borrow_mut().hit_rects = hits;
    }

    pub fn panel_mut(&self) -> std::cell::RefMut<'_, DetailsPanelState> {
        self.ivars().panel.borrow_mut()
    }

    fn render(&self) {
        let state = self.ivars().state.borrow();
        let bounds = self.bounds();
        let hits = render_and_collect_hits(&state, &self.ivars().panel.borrow(), bounds);
        {
            let mut panel = self.ivars().panel.borrow_mut();
            panel.hit_rects = hits;
            render_panel(&state, &panel, bounds);
        }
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

/// 简化布局尺寸估算（宽度按 panel_width，高度按内容估算；由实际绘制时使用）
pub fn layout_size(state: &AppState) -> CGSize {
    let width = panel_width(state);
    // 高度：顶部栏 ~30 + 内容区按平台
    let height = content_height(state);
    CGSize::new(width, height)
}

fn content_height(state: &AppState) -> f64 {
    let platforms = state.config.enabled_platforms();
    if platforms.is_empty() {
        return 70.0;
    }
    let is_chart = state.config.data_display_mode == DataDisplayMode::Chart;
    let mut max_html = 0.0f64;
    if platforms.contains(&Platform::Zhipu) {
        max_html = max_html.max(if is_chart { 118.0 } else { 128.0 });
    }
    if platforms.contains(&Platform::DeepSeek) {
        max_html = max_html.max(if is_chart { 140.0 } else { 88.0 });
    }
    if platforms.contains(&Platform::OpenCodeGo) {
        max_html = max_html.max(if is_chart { 186.0 } else { 205.0 });
    }
    // 顶部栏 30 + 内容 + 上下内边距
    30.0 + max_html + 15.0
}

fn render_panel(state: &AppState, panel: &DetailsPanelState, bounds: CGRect) {
    let width = bounds.size.width;
    let is_chart = state.config.data_display_mode == DataDisplayMode::Chart;
    let platforms = state.config.enabled_platforms();
    let selection = selection_of(state, panel.selected_platform);

    // 清空背景（保留菜单本身的底色，因此不绘制背景）
    let _ = is_chart;
    let padding: f64 = 14.0;
    let top: f64 = 6.0;
    let mut hit_rects: Vec<HitRect> = Vec::new();

    // 顶部栏
    let header_y = top;
    let header_height = 18.0;
    let mut x = padding;
    if platforms.len() > 1 {
        for platform in &platforms {
            let selected = Some(*platform) == selection;
            let (tab_w, tab_rect) = draw_tab(platform, selected, x, header_y, header_height);
            hit_rects.push(HitRect {
                rect: tab_rect,
                target: HitTarget::Tab(*platform),
            });
            x += tab_w + 6.0;
        }
    } else if let Some(platform) = platforms.first() {
        draw_platform_title(platform, x, header_y, header_height);
    } else {
        draw_text_simple("T·量", semibold(12.0), &label_color(), x, header_y, 200.0, header_height);
    }

    // 右上角配置齿轮
    let gear_size = 22.0;
    let gear_rect = CGRect::new(
        CGPoint::new(width - padding - gear_size, header_y - 2.0),
        CGSize::new(gear_size, gear_size),
    );
    if panel.config_hover {
        let bg = unsafe { NSColor::labelColor().colorWithAlphaComponent(0.1) };
        fill_rounded_rect(gear_rect, 5.0, &bg);
    }
    draw_gear(gear_rect, panel.config_hover);
    hit_rects.push(HitRect {
        rect: gear_rect,
        target: HitTarget::OpenConfig,
    });

    // 分割线
    let line_y = top + header_height + 6.0;
    fill_rect(
        CGRect::new(CGPoint::new(padding, line_y - 0.5), CGSize::new(width - padding * 2.0, 1.0)),
        &separator_color(),
    );

    let content_top = line_y + 10.0;
    if platforms.is_empty() {
        draw_text_simple(
            "没有启用的平台",
            system_font(12.0),
            &secondary_label_color(),
            padding,
            content_top,
            width - padding * 2.0,
            18.0,
        );
    } else if let Some(selected) = selection {
        match state.config.data_display_mode {
            DataDisplayMode::Text => match selected {
                Platform::Zhipu => draw_zhipu_text(state, padding, content_top, width - padding * 2.0),
                Platform::DeepSeek => draw_deepseek_text(state, padding, content_top, width - padding * 2.0),
                Platform::OpenCodeGo => draw_opencode_go_text(state, padding, content_top, width - padding * 2.0),
            },
            DataDisplayMode::Chart => match selected {
                Platform::Zhipu => draw_zhipu_chart(state, padding, content_top, width - padding * 2.0),
                Platform::DeepSeek => draw_deepseek_chart(state, padding, content_top, width - padding * 2.0),
                Platform::OpenCodeGo => draw_opencode_go_chart(state, padding, content_top, width - padding * 2.0),
            },
        }
    }

    // 保存点击区域
    // 注意 render_panel 接收的是快照 panel（不可变），由调用方在需要时回写 hit_rects
    // 这里通过 unsafe 方式不可行；改由 DetailsPanelView 在 render 前后同步。
    // 见 DetailsPanelView::render 中的处理。
    let _ = hit_rects;
}

/// DetailsPanelView 渲染时的 hit_rects 更新辅助：调用 render_panel 并收集点击区域。
fn render_and_collect_hits(state: &AppState, _panel: &DetailsPanelState, bounds: CGRect) -> Vec<HitRect> {
    // 重新执行一次布局计算，输出 hit_rects（layout 算法与 render_panel 保持一致）
    let width = bounds.size.width;
    let platforms = state.config.enabled_platforms();
    let padding = 14.0;
    let top = 6.0;
    let header_y = top;
    let header_height = 18.0;
    let mut hit_rects = Vec::new();
    let mut x = padding;
    if platforms.len() > 1 {
        for platform in &platforms {
            let label_w = {
                let font = system_font_weight(12.0, unsafe { NSFontWeightRegular });
                let attrs = text_attributes(&font, &label_color(), None);
                let s = NSString::from_str(platform.display_name());
                let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
                size.width
            };
            let icon_h = platform_icon_height(*platform);
            let icon_w = crate::platform_icon::PlatformIcon::default_icon(*platform)
                .map(|i| if i.size().height > 0.0 { icon_h * i.size().width / i.size().height } else { 0.0 })
                .unwrap_or(0.0);
            let has_icon = crate::platform_icon::PlatformIcon::default_icon(*platform).is_some();
            let tab_w = if has_icon { icon_w + 4.0 } else { 0.0 } + label_w;
            let rect = CGRect::new(CGPoint::new(x, header_y - 3.0), CGSize::new(tab_w, header_height + 6.0));
            hit_rects.push(HitRect { rect, target: HitTarget::Tab(*platform) });
            x += tab_w + 6.0;
        }
    }
    let gear_rect = CGRect::new(
        CGPoint::new(width - padding - 22.0, header_y - 2.0),
        CGSize::new(22.0, 22.0),
    );
    hit_rects.push(HitRect { rect: gear_rect, target: HitTarget::OpenConfig });
    hit_rects
}

// MARK: - 绘制辅助

fn draw_text_simple(text: &str, font: Retained<objc2_app_kit::NSFont>, color: &NSColor, x: f64, y: f64, _width: f64, height: f64) {
    let attrs = text_attributes(&font, color, None);
    let string = NSString::from_str(text);
    let size: CGSize = unsafe { msg_send![&string, sizeWithAttributes: &*attrs] };
    let point = CGPoint::new(x, y + (height - size.height) / 2.0);
    unsafe {
        let _: () = msg_send![&string, drawAtPoint: point, withAttributes: &*attrs];
    }
}

fn draw_text_right(text: &str, font: Retained<objc2_app_kit::NSFont>, color: &NSColor, x: f64, y: f64, width: f64, height: f64) {
    let attrs = text_attributes(&font, color, None);
    let string = NSString::from_str(text);
    let size: CGSize = unsafe { msg_send![&string, sizeWithAttributes: &*attrs] };
    let real_x = x + width - size.width;
    let point = CGPoint::new(real_x, y + (height - size.height) / 2.0);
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

fn draw_tab(platform: &Platform, selected: bool, x: f64, y: f64, height: f64) -> (f64, CGRect) {
    let label = platform.display_name();
    let font = if selected {
        system_font_weight(12.0, unsafe { NSFontWeightSemibold })
    } else {
        system_font_weight(12.0, unsafe { NSFontWeightRegular })
    };
    let tab_color = if selected { label_color() } else { secondary_label_color() };
    let attrs = text_attributes(&font, &tab_color, None);
    let s = NSString::from_str(label);
    let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
    let icon_size: f64 = if crate::platform_icon::PlatformIcon::default_icon(*platform).is_some() { 4.0 } else { 0.0 };
    let icon_w = crate::platform_icon::PlatformIcon::default_icon(*platform)
        .map(|i| {
            let h = platform_icon_height(*platform);
            if i.size().height > 0.0 { h * i.size().width / i.size().height } else { h }
        })
        .unwrap_or(0.0);
    let content_w = icon_w + icon_size + size.width;
    // 图标
    if icon_w > 0.0 {
        draw_platform_icon(*platform, x, y + height / 2.0);
    }
    // 文本
    let text_x = x + icon_w + icon_size;
    unsafe {
        let _: () = msg_send![
            &s,
            drawWithRect: CGRect::new(CGPoint::new(text_x, y + (height - size.height) / 2.0), CGSize::new(size.width + 1.0, size.height)),
            options: 0usize,
            attributes: &*attrs,
            context: std::ptr::null_mut::<AnyObject>()
        ];
    }
    // 选中下划线（与内容等宽，紧贴分割线上方）
    if selected {
        let underline_rect = CGRect::new(
            CGPoint::new(x, y + height + 3.0),
            CGSize::new(content_w, 2.0),
        );
        fill_rounded_rect(underline_rect, 1.0, &accent_color());
    }
    (content_w, CGRect::new(CGPoint::new(x, y - 3.0), CGSize::new(content_w, height + 6.0)))
}

fn draw_platform_title(platform: &Platform, x: f64, y: f64, height: f64) {
    let w = draw_platform_icon(*platform, x, y + height / 2.0);
    let font = system_font_weight(12.0, unsafe { NSFontWeightSemibold });
    draw_text_simple(
        platform.display_name(),
        font,
        &label_color(),
        x + w + 4.0,
        y,
        200.0,
        height,
    );
}

/// 绘制齿轮图标（用 SF Symbol）
fn draw_gear(rect: CGRect, hovered: bool) {
    if let Some(image) = unsafe {
        NSImage::imageWithSystemSymbolName_accessibilityDescription(ns_string!("gearshape"), None)
    } {
        let color = if hovered { label_color() } else { secondary_label_color() };
        let _ = color;
        let size = image.size();
        // 简单绘制：居中到 rect
        let side = 13.0;
        let draw_rect = CGRect::new(
            CGPoint::new(
                rect.origin.x + (rect.size.width - side) / 2.0,
                rect.origin.y + (rect.size.height - side) / 2.0,
            ),
            CGSize::new(side, side),
        );
        let _ = size;
        image.drawInRect(draw_rect);
    }
}

// MARK: - 文本模式内容绘制

fn draw_zhipu_text(state: &AppState, x: f64, y: f64, width: f64) {
    let mut cy = y;
    let five = state.zhipu_usage.as_ref().and_then(|u| u.five_hour.as_ref());
    draw_quota_block(
        "5小时额度",
        five,
        state,
        UsageSummary::FIVE_HOUR_WINDOW_MINUTES,
        x,
        cy,
        width,
    );
    cy += 62.0;
    fill_rect(CGRect::new(CGPoint::new(x, cy), CGSize::new(width, 1.0)), &separator_color());
    cy += 10.0;
    let weekly = state.zhipu_usage.as_ref().and_then(|u| u.weekly.as_ref());
    draw_quota_block(
        "周额度",
        weekly,
        state,
        UsageSummary::WEEKLY_WINDOW_MINUTES,
        x,
        cy,
        width,
    );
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
    let title_font = semibold(13.0);
    let percent_text = detail
        .map(|d| format!("{}%", d.display_percent(state.config.usage_display_scheme)))
        .unwrap_or_else(|| "--%".to_string());
    let color = ns_color_for_scheme(usage_color(
        detail,
        state.config.color_display_scheme,
        window_minutes,
        Utc::now(),
    ));
    draw_text_simple(title, title_font.clone(), &label_color(), x, y, 150.0, 18.0);
    draw_text_right(&percent_text, rounded_font(13.0, unsafe { NSFontWeightSemibold }), &color, x, y, width, 18.0);
    // Grid
    let row1_y = y + 22.0;
    let small = system_font(12.0);
    draw_text_simple("积分", small.clone(), &secondary_label_color(), x, row1_y, 60.0, 16.0);
    let points = match detail {
        Some(d) => format!("{} / {}", format_thousands(d.current_value), format_thousands(d.usage)),
        None => "--".to_string(),
    };
    draw_text_right(&points, mono_digit_font(12.0, unsafe { NSFontWeightRegular }), &label_color(), x, row1_y, width, 16.0);
    let row2_y = row1_y + 18.0;
    draw_text_simple("重置", small, &secondary_label_color(), x, row2_y, 60.0, 16.0);
    draw_text_right(
        &reset_date_time(detail.and_then(|d| d.next_reset_time)),
        mono_digit_font(12.0, unsafe { NSFontWeightRegular }),
        &label_color(),
        x,
        row2_y,
        width,
        16.0,
    );
}

fn draw_deepseek_text(state: &AppState, x: f64, y: f64, width: f64) {
    let balance = state.deepseek_balance.as_ref();
    let title_font = semibold(13.0);
    let text = balance.map(|b| b.display_text()).unwrap_or_else(|| "¥--".to_string());
    let color = ns_color_for_scheme(balance_color(balance, state.config.deepseek.low_balance_threshold));
    draw_text_simple("余额", title_font, &label_color(), x, y, 100.0, 18.0);
    draw_text_right(&text, rounded_font(13.0, unsafe { NSFontWeightSemibold }), &color, x, y, width, 18.0);
    let row1_y = y + 22.0;
    let small = system_font(12.0);
    draw_text_simple("赠送", small.clone(), &secondary_label_color(), x, row1_y, 60.0, 16.0);
    let granted = balance.map(|b| format!("{}", crate::models::format_amount(b.granted))).unwrap_or_else(|| "--".to_string());
    draw_text_right(&granted, mono_digit_font(12.0, unsafe { NSFontWeightRegular }), &label_color(), x, row1_y, width, 16.0);
    let row2_y = row1_y + 18.0;
    draw_text_simple("充值", small.clone(), &secondary_label_color(), x, row2_y, 60.0, 16.0);
    let topped = balance.map(|b| format!("{}", crate::models::format_amount(b.topped_up))).unwrap_or_else(|| "--".to_string());
    draw_text_right(&topped, mono_digit_font(12.0, unsafe { NSFontWeightRegular }), &label_color(), x, row2_y, width, 16.0);
    if let Some(b) = balance {
        if !b.is_available {
            let row3_y = row2_y + 18.0;
            draw_text_simple("状态", small, &secondary_label_color(), x, row3_y, 60.0, 16.0);
            draw_text_right("不可用", system_font(12.0), &red_color(), x, row3_y, width, 16.0);
        }
    }
}

fn draw_opencode_go_text(state: &AppState, x: f64, y: f64, width: f64) {
    let summary = state.opencode_go_usage.as_ref();
    let windows: [(&str, Option<&crate::models::OpenCodeGoWindowDetail>, f64); 3] = [
        ("5小时额度", summary.and_then(|s| s.rolling.as_ref()), OpenCodeGoSummary::ROLLING_WINDOW_MINUTES),
        ("周额度", summary.and_then(|s| s.weekly.as_ref()), OpenCodeGoSummary::WEEKLY_WINDOW_MINUTES),
        ("月额度", summary.and_then(|s| s.monthly.as_ref()), OpenCodeGoSummary::MONTHLY_WINDOW_MINUTES),
    ];
    let mut cy = y;
    for (i, (title, window, window_minutes)) in windows.iter().enumerate() {
        if i > 0 {
            fill_rect(CGRect::new(CGPoint::new(x, cy - 4.0), CGSize::new(width, 1.0)), &separator_color());
            cy += 8.0;
        }
        let title_font = semibold(13.0);
        let percent_text = window
            .map(|w| w.percent_text(state.config.usage_display_scheme))
            .unwrap_or_else(|| "--%".to_string());
        let color = ns_color_for_scheme(window_color(
            *window,
            state.config.color_display_scheme,
            *window_minutes,
            Utc::now(),
        ));
        draw_text_simple(title, title_font, &label_color(), x, cy, 150.0, 18.0);
        draw_text_right(&percent_text, rounded_font(13.0, unsafe { NSFontWeightSemibold }), &color, x, cy, width, 18.0);
        let row1_y = cy + 22.0;
        let small = system_font(12.0);
        draw_text_simple("状态", small.clone(), &secondary_label_color(), x, row1_y, 60.0, 16.0);
        let status_text = window.map(|w| w.status_text()).unwrap_or_else(|| "--".to_string());
        let status_color = match window.and_then(|w| w.status.as_deref()) {
            Some("ok") | None => label_color(),
            _ => orange_color(),
        };
        draw_text_right(&status_text, small.clone(), &status_color, x, row1_y, width, 16.0);
        let row2_y = row1_y + 18.0;
        draw_text_simple("重置", small, &secondary_label_color(), x, row2_y, 60.0, 16.0);
        draw_text_right(
            &reset_date_time(window.and_then(|w| w.next_reset_time)),
            mono_digit_font(12.0, unsafe { NSFontWeightRegular }),
            &label_color(),
            x,
            row2_y,
            width,
            16.0,
        );
        cy += 62.0;
    }
}

// MARK: - 图表模式内容绘制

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
    // 轨道
    let track_color = unsafe { NSColor::labelColor().colorWithAlphaComponent(0.13) };
    stroke_arc_trim(rect, 0.0, 1.0, &track_color, line_width, false);
    let clamped = progress.clamp(0.0, 1.0);
    if clamped > 0.0 {
        stroke_arc_trim(rect, 0.0, clamped, color, line_width, true);
    }
    // 时间刻度
    if let Some(marker) = time_marker {
        let marker_deg = marker.clamp(0.0, 1.0) * 360.0;
        let marker_len = line_width + 3.0;
        let radius = ring_d / 2.0;
        // 从 12 点顺时针旋转 marker_deg：先计算位置
        let theta = (-90.0f64 + marker_deg).to_radians();
        let tip = CGPoint::new(center.x + radius * theta.cos(), center.y + radius * theta.sin());
        let span: f64 = 4.0; // 约 2pt 宽
        let t1 = theta - span.to_radians();
        let t2 = theta + span.to_radians();
        let p1 = CGPoint::new(center.x + (radius - marker_len / 2.0) * t1.cos(), center.y + (radius - marker_len / 2.0) * t1.sin());
        let p2 = CGPoint::new(center.x + (radius + marker_len / 2.0) * t1.cos(), center.y + (radius + marker_len / 2.0) * t1.sin());
        let p3 = CGPoint::new(center.x + (radius + marker_len / 2.0) * t2.cos(), center.y + (radius + marker_len / 2.0) * t2.sin());
        let p4 = CGPoint::new(center.x + (radius - marker_len / 2.0) * t2.cos(), center.y + (radius - marker_len / 2.0) * t2.sin());
        let marker_color = unsafe { NSColor::labelColor().colorWithAlphaComponent(0.85) };
        marker_color.setFill();
        let path = NSBezierPath::bezierPath();
        path.moveToPoint(p1);
        path.lineToPoint(p2);
        path.lineToPoint(p3);
        path.lineToPoint(p4);
        path.closePath();
        path.fill();
        let _ = tip;
    }
    // 中心文字
    let text_w = diameter - line_width * 2.0 - 6.0;
    let value_font = rounded_font(value_font_size, unsafe { NSFontWeightSemibold });
    let attrs = text_attributes(&value_font, color, None);
    let s = NSString::from_str(percent_text);
    let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
    let ty = center.y - size.height + 1.0;
    unsafe {
        let _: () = msg_send![
            &s,
            drawWithRect: CGRect::new(CGPoint::new(center.x - text_w / 2.0, ty), CGSize::new(text_w, size.height)),
            options: 0usize,
            attributes: &*attrs,
            context: std::ptr::null_mut::<AnyObject>()
        ];
    }
    let sub_font = system_font(sub_font_size);
    let label = NSString::from_str(sub_label);
    let sub_attrs = text_attributes(&sub_font, &secondary_label_color(), None);
    let sub_size: CGSize = unsafe { msg_send![&label, sizeWithAttributes: &*sub_attrs] };
    unsafe {
        let _: () = msg_send![
            &label,
            drawWithRect: CGRect::new(CGPoint::new(center.x - text_w / 2.0, ty + size.height), CGSize::new(text_w, sub_size.height)),
            options: 0usize,
            attributes: &*sub_attrs,
            context: std::ptr::null_mut::<AnyObject>()
        ];
    }
}

fn draw_ring_card_background(rect: CGRect) {
    let bg = unsafe { NSColor::labelColor().colorWithAlphaComponent(0.05) };
    fill_rounded_rect(rect, 8.0, &bg);
}

fn draw_zhipu_chart(state: &AppState, x: f64, y: f64, width: f64) {
    let gap = 8.0;
    let card_w = (width - gap) / 2.0;
    let usage = state.zhipu_usage.as_ref();
    let cards: [(&str, Option<&QuotaDetail>, f64); 2] = [
        ("5小时额度", usage.and_then(|u| u.five_hour.as_ref()), UsageSummary::FIVE_HOUR_WINDOW_MINUTES),
        ("周额度", usage.and_then(|u| u.weekly.as_ref()), UsageSummary::WEEKLY_WINDOW_MINUTES),
    ];
    for (i, (title, detail, window_minutes)) in cards.iter().enumerate() {
        let card_x = x + i as f64 * (card_w + gap);
        let card_rect = CGRect::new(CGPoint::new(card_x, y), CGSize::new(card_w, 112.0));
        draw_ring_card_background(card_rect);
        let center = CGPoint::new(card_x + card_w / 2.0, y + 8.0 + 37.0);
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
        let color = ns_color_for_scheme(usage_color(*detail, state.config.color_display_scheme, *window_minutes, Utc::now()));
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
        draw_quota_ring(center, 74.0, 7.0, progress, &percent_text, sub_label, &color, time_marker, 15.0, 9.0);
        // 标题
        let title_font = semibold(12.0);
        let attrs = text_attributes(&title_font, &label_color(), None);
        let s = NSString::from_str(title);
        let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
        unsafe {
            let _: () = msg_send![
                &s,
                drawWithRect: CGRect::new(CGPoint::new(card_x + (card_w - size.width) / 2.0, y + 8.0 + 74.0 + 6.0), CGSize::new(size.width + 1.0, size.height)),
                options: 0usize,
                attributes: &*attrs,
                context: std::ptr::null_mut::<AnyObject>()
            ];
        }
        // 积分
        let points = match detail {
            Some(d) => format!("积分 {}/{}", format_thousands(d.current_value), format_thousands(d.usage)),
            None => "积分 --".to_string(),
        };
        draw_text_simple(&points, mono_digit_font(10.5, unsafe { NSFontWeightRegular }), &secondary_label_color(), card_x + 5.0, y + 8.0 + 74.0 + 26.0, card_w - 10.0, 12.0);
        // 重置
        let reset = format!("重置 {}", short_reset_date_time(detail.and_then(|d| d.next_reset_time)));
        draw_text_simple(&reset, mono_digit_font(10.5, unsafe { NSFontWeightRegular }), &secondary_label_color(), card_x + 5.0, y + 8.0 + 74.0 + 40.0, card_w - 10.0, 12.0);
    }
}

fn draw_deepseek_chart(state: &AppState, x: f64, y: f64, width: f64) {
    let balance = state.deepseek_balance.as_ref();
    let threshold = state.config.deepseek.low_balance_threshold;
    let donut_d = 84.0;
    let donut_center = CGPoint::new(x + donut_d / 2.0, y + donut_d / 2.0);
    draw_balance_donut(donut_center, donut_d, 8.5, balance, threshold);
    // 图例
    let legend_x = x + donut_d + 14.0;
    let legend_w = width - donut_d - 14.0;
    let topped_up_color = unsafe { NSColor::systemIndigoColor() };
    let granted_color = unsafe { NSColor::systemMintColor() };
    let rows: [(&str, &NSColor, String); 2] = [
        (
            "充值",
            &topped_up_color,
            balance.map(|b| crate::models::format_amount(b.topped_up)).unwrap_or_else(|| "--".to_string()),
        ),
        (
            "赠送",
            &granted_color,
            balance.map(|b| crate::models::format_amount(b.granted)).unwrap_or_else(|| "--".to_string()),
        ),
    ];
    for (i, (label, color, value)) in rows.iter().enumerate() {
        let row_y = y + 12.0 + i as f64 * 22.0;
        let dot = CGRect::new(CGPoint::new(legend_x, row_y + 5.0), CGSize::new(7.0, 7.0));
        fill_oval(dot, color);
        draw_text_simple(label, system_font(12.0), &secondary_label_color(), legend_x + 13.0, row_y, 60.0, 16.0);
        draw_text_right(value, medium(12.0), &label_color(), legend_x, row_y, legend_w, 16.0);
    }
    if let Some(b) = balance {
        if !b.is_available {
            draw_text_simple("状态：不可用", medium(11.0), &red_color(), legend_x, y + 12.0 + 44.0, legend_w, 16.0);
        }
    }
    // 低余额水位条
    let bar_y = y + donut_d + 14.0;
    fill_rect(CGRect::new(CGPoint::new(x, bar_y - 6.0), CGSize::new(width, 1.0)), &separator_color());
    let bar_title_y = bar_y + 2.0;
    let color = ns_color_for_scheme(balance_color(balance, threshold));
    draw_text_simple("低余额水位", system_font(11.0), &secondary_label_color(), x, bar_title_y, 100.0, 14.0);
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
    draw_text_right(
        &format!("{band_text} · 阈值 {threshold_text}"),
        system_font(11.0),
        &color,
        x,
        bar_title_y,
        width,
        14.0,
    );
    // 水位条
    let track_y = bar_title_y + 18.0;
    let track_rect = CGRect::new(CGPoint::new(x, track_y), CGSize::new(width, 6.0));
    let track_bg = unsafe { NSColor::labelColor().colorWithAlphaComponent(0.13) };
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
        let fill_rect_ = CGRect::new(CGPoint::new(x, track_y), CGSize::new(fill_w, 6.0));
        fill_rounded_rect(fill_rect_, 3.0, &color);
    }
    if threshold > 0.0 {
        let tick1 = CGRect::new(CGPoint::new(x + width * 0.25, track_y - 2.0), CGSize::new(1.0, 10.0));
        let tick2 = CGRect::new(CGPoint::new(x + width * 0.75, track_y - 2.0), CGSize::new(1.0, 10.0));
        let tick_color = unsafe { NSColor::labelColor().colorWithAlphaComponent(0.35) };
        fill_rect(tick1, &tick_color);
        fill_rect(tick2, &tick_color);
    }
}

fn draw_balance_donut(center: CGPoint, diameter: f64, line_width: f64, balance: Option<&BalanceSummary>, threshold: f64) {
    let ring_d = diameter - line_width;
    let rect = CGRect::new(
        CGPoint::new(center.x - ring_d / 2.0, center.y - ring_d / 2.0),
        CGSize::new(ring_d, ring_d),
    );
    let track_color = unsafe { NSColor::labelColor().colorWithAlphaComponent(0.13) };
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
    // 中心文字
    let label_font = system_font(9.0);
    let attrs = text_attributes(&label_font, &secondary_label_color(), None);
    let label = NSString::from_str("余额");
    let label_size: CGSize = unsafe { msg_send![&label, sizeWithAttributes: &*attrs] };
    let text_w = diameter - line_width * 2.0 - 8.0;
    unsafe {
        let _: () = msg_send![
            &label,
            drawWithRect: CGRect::new(CGPoint::new(center.x - text_w / 2.0, center.y - label_size.height - 1.0), CGSize::new(text_w, label_size.height)),
            options: 0usize,
            attributes: &*attrs,
            context: std::ptr::null_mut::<AnyObject>()
        ];
    }
    let value_text = balance.map(|b| b.display_text()).unwrap_or_else(|| "¥--".to_string());
    let value_font = rounded_font(13.0, unsafe { NSFontWeightSemibold });
    let value_color = ns_color_for_scheme(balance_color(balance, threshold));
    let value_attrs = text_attributes(&value_font, &value_color, None);
    let value = NSString::from_str(&value_text);
    let value_size: CGSize = unsafe { msg_send![&value, sizeWithAttributes: &*value_attrs] };
    unsafe {
        let _: () = msg_send![
            &value,
            drawWithRect: CGRect::new(CGPoint::new(center.x - text_w / 2.0, center.y + 1.0), CGSize::new(text_w, value_size.height)),
            options: 0usize,
            attributes: &*value_attrs,
            context: std::ptr::null_mut::<AnyObject>()
        ];
    }
}

fn draw_opencode_go_chart(state: &AppState, x: f64, y: f64, width: f64) {
    let summary = state.opencode_go_usage.as_ref();
    let gap = 8.0;
    let col_w = (width - gap * 2.0) / 3.0;
    let windows: [(&str, Option<&crate::models::OpenCodeGoWindowDetail>, f64); 3] = [
        ("5小时", summary.and_then(|s| s.rolling.as_ref()), OpenCodeGoSummary::ROLLING_WINDOW_MINUTES),
        ("周额度", summary.and_then(|s| s.weekly.as_ref()), OpenCodeGoSummary::WEEKLY_WINDOW_MINUTES),
        ("月额度", summary.and_then(|s| s.monthly.as_ref()), OpenCodeGoSummary::MONTHLY_WINDOW_MINUTES),
    ];
    for (i, (title, window, window_minutes)) in windows.iter().enumerate() {
        let col_x = x + i as f64 * (col_w + gap);
        let center = CGPoint::new(col_x + col_w / 2.0, y + 32.0);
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
        let color = ns_color_for_scheme(window_color(*window, state.config.color_display_scheme, *window_minutes, Utc::now()));
        let time_marker = if state.config.color_display_scheme == crate::config::ColorDisplayScheme::Progress && window.and_then(|w| w.percent).is_some() {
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
        let title_font = semibold(11.0);
        let attrs = text_attributes(&title_font, &label_color(), None);
        let s = NSString::from_str(title);
        let size: CGSize = unsafe { msg_send![&s, sizeWithAttributes: &*attrs] };
        unsafe {
            let _: () = msg_send![
                &s,
                drawWithRect: CGRect::new(CGPoint::new(col_x + (col_w - size.width) / 2.0, y + 64.0 + 5.0), CGSize::new(size.width + 1.0, size.height)),
                options: 0usize,
                attributes: &*attrs,
                context: std::ptr::null_mut::<AnyObject>()
            ];
        }
    }
    // 分隔 + 明细
    let detail_top = y + 64.0 + 26.0;
    fill_rect(CGRect::new(CGPoint::new(x, detail_top), CGSize::new(width, 1.0)), &separator_color());
    let row_h = 20.0;
    for (i, (title, window, _)) in windows.iter().enumerate() {
        let row_y = detail_top + 8.0 + i as f64 * row_h;
        let small = system_font(11.0);
        draw_text_simple(title, small.clone(), &secondary_label_color(), x, row_y, 50.0, 16.0);
        let status_text = window.map(|w| w.status_text()).unwrap_or_else(|| "--".to_string());
        let status_color = match window.and_then(|w| w.status.as_deref()) {
            Some("ok") | None => label_color(),
            _ => orange_color(),
        };
        draw_text_simple(&status_text, small.clone(), &status_color, x + 52.0, row_y, 100.0, 16.0);
        draw_text_right(
            &reset_date_time(window.and_then(|w| w.next_reset_time)),
            mono_digit_font(11.0, unsafe { NSFontWeightRegular }),
            &secondary_label_color(),
            x,
            row_y,
            width,
            16.0,
        );
    }
}


