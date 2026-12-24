use std::cell::RefCell;
use std::rc::{Rc, Weak};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBezelStyle, NSButton, NSCellImagePosition, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSFontWeightMedium, NSFontWeightSemibold,
    NSImage, NSImageSymbolConfiguration, NSLineBreakMode, NSScrollView, NSSecureTextField,
    NSSegmentDistribution, NSSegmentStyle, NSSegmentSwitchTracking, NSSegmentedControl, NSStepper,
    NSSwitch, NSTextAlignment, NSTextField, NSView, NSWindow, NSWindowDelegate,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{ns_string, NSArray, NSNotification, NSObject, NSString};

use crate::config::{
    ColorDisplayScheme, Config, DataDisplayMode, Platform, StatusBarDisplayMode, UsageDisplayScheme,
};
use crate::drawing::{
    fill_rect, fill_rounded_rect, label_color, red_color, secondary_label_color, system_font,
    system_font_weight,
};
use crate::state::AppState;

/// 主线程共享的应用状态与 UI 回调
pub struct UiContext {
    pub state: Rc<RefCell<AppState>>,
    /// 打开配置窗口
    pub open_config: RefCell<Option<Box<dyn FnMut()>>>,
    /// 退出应用
    pub quit: RefCell<Option<Box<dyn FnMut()>>>,
    /// 请求刷新状态栏
    pub request_refresh: RefCell<Option<Box<dyn FnMut()>>>,
    /// 配置窗口持有
    pub config_window: RefCell<Option<Retained<NSWindow>>>,
    /// 配置窗口控制器持有
    pub config_controller: RefCell<Option<Retained<AnyObject>>>,
    /// 配置窗口关闭代理持有（NSWindow.delegate 是弱引用，必须由这里保活）
    pub config_close_delegate: RefCell<Option<Retained<AnyObject>>>,
}

impl UiContext {
    pub fn new(state: Rc<RefCell<AppState>>) -> Rc<Self> {
        Rc::new(Self {
            state,
            open_config: RefCell::new(None),
            quit: RefCell::new(None),
            request_refresh: RefCell::new(None),
            config_window: RefCell::new(None),
            config_controller: RefCell::new(None),
            config_close_delegate: RefCell::new(None),
        })
    }
}

// MARK: - 分组卡片文档视图

enum DocItem {
    Card { top: f64, height: f64 },
    Sep { y: f64 },
}

struct DocIvars {
    items: RefCell<Vec<DocItem>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DocIvars]
    struct DocView;

    unsafe impl NSObjectProtocol for DocView {}

    impl DocView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: CGRect) {
            let bounds = self.bounds();
            let width = bounds.size.width;
            let dark = current_is_dark();
            let bg = if dark {
                NSColor::colorWithSRGBRed_green_blue_alpha(40.0 / 255.0, 40.0 / 255.0, 40.0 / 255.0, 1.0)
            } else {
                NSColor::colorWithSRGBRed_green_blue_alpha(246.0 / 255.0, 246.0 / 255.0, 246.0 / 255.0, 1.0)
            };
            fill_rect(bounds, &bg);

            let card_fill = if dark {
                NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.016)
            } else {
                NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.016)
            };
            let card_border = if dark {
                NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.16)
            } else {
                NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.07)
            };
            let sep_color = if dark {
                NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.06)
            } else {
                NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.06)
            };

            let items = self.ivars().items.borrow();
            for item in items.iter() {
                match item {
                    DocItem::Card { top, height } => {
                        let rect = CGRect::new(
                            CGPoint::new(20.0, *top),
                            CGSize::new((width - 40.0).max(0.0), *height),
                        );
                        fill_rounded_rect(rect, 10.0, &card_fill);
                        let path = unsafe {
                            objc2_app_kit::NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                                rect, 10.0, 10.0,
                            )
                        };
                        path.setLineWidth(1.0);
                        card_border.setStroke();
                        path.stroke();
                    }
                    DocItem::Sep { y } => {
                        fill_rect(
                            CGRect::new(
                                CGPoint::new(30.0, *y),
                                CGSize::new((width - 60.0).max(0.0), 1.0),
                            ),
                            &sep_color,
                        );
                    }
                }
            }
        }
    }
);

impl DocView {
    fn new(mtm: MainThreadMarker, frame: CGRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DocIvars {
            items: RefCell::new(Vec::new()),
        });
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    fn add_item(&self, item: DocItem) {
        self.ivars().items.borrow_mut().push(item);
    }

    fn set_item_height(&self, index: usize, height: f64) {
        let mut items = self.ivars().items.borrow_mut();
        if let Some(DocItem::Card { height: h, .. }) = items.get_mut(index) {
            *h = height;
        }
        drop(items);
        self.setNeedsDisplay(true);
    }
}

fn current_is_dark() -> bool {
    let appearance = objc2_app_kit::NSAppearance::currentDrawingAppearance();
    appearance.name().to_string().contains("Dark")
}

// MARK: - 底部分隔线

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct HairlineView;

    impl HairlineView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: CGRect) {
            let bounds = self.bounds();
            let dark = current_is_dark();
            let color = if dark {
                NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.1)
            } else {
                NSColor::colorWithSRGBRed_green_blue_alpha(0.0, 0.0, 0.0, 0.1)
            };
            fill_rect(bounds, &color);
        }
    }
);

impl HairlineView {
    fn new(mtm: MainThreadMarker, frame: CGRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

// MARK: - 配置窗口关闭释放

/// 配置窗口关闭时释放整棵视图树与控制器引用（窗口对象本身仍由 UiContext 持有）：
/// 否则约束、输入框、按钮等会随窗口常驻，占用约 9–10MB
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ConfigWindowCloseIvars]
    struct ConfigWindowCloseDelegate;

    unsafe impl NSObjectProtocol for ConfigWindowCloseDelegate {}

    unsafe impl NSWindowDelegate for ConfigWindowCloseDelegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            let Some(ctx) = self.ivars().ctx.upgrade() else { return };
            // 先从槽位移除，保证关闭后立刻再打开配置页时不会复用已关闭的旧窗口
            let window = ctx.config_window.borrow_mut().take();
            let controller = ctx.config_controller.borrow_mut().take();
            let delegate = ctx.config_close_delegate.borrow_mut().take();
            if let Some(window) = &window {
                window.setDelegate(None);
            }
            // 把窗口/控制器/代理本身的释放延后到下一轮 runloop：
            // 避免在 NSWindow 关闭流程中丢弃最后一个强引用导致释放中对象仍被 AppKit 访问
            let pending = RefCell::new(Some((window, controller, delegate)));
            let block = block2::RcBlock::new(move || {
                let _ = pending.borrow_mut().take();
            });
            let run_loop = objc2_foundation::NSRunLoop::currentRunLoop();
            unsafe {
                run_loop.performBlock(&block);
            }
        }
    }
);

struct ConfigWindowCloseIvars {
    ctx: Weak<UiContext>,
}

impl ConfigWindowCloseDelegate {
    fn new(mtm: MainThreadMarker, ctx: Weak<UiContext>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ConfigWindowCloseIvars { ctx });
        unsafe { msg_send![super(this), init] }
    }
}

// MARK: - 配置控制器

pub struct ConfigFormIvars {
    pub ctx: Rc<UiContext>,
    pub draft: RefCell<Config>,
    pub selected_platform: RefCell<Platform>,
    pub controls: RefCell<ConfigControls>,
}

#[derive(Default)]
pub struct ConfigControls {
    // 平台切换
    pub platform_segments: Option<Retained<NSSegmentedControl>>,
    // 平台字段
    pub zhipu_enabled: Option<Retained<NSSwitch>>,
    pub zhipu_url: Option<Retained<NSTextField>>,
    pub zhipu_key: Option<Retained<NSTextField>>,
    pub zhipu_key_secure: Option<Retained<NSSecureTextField>>,
    pub zhipu_key_eye: Option<Retained<NSButton>>,
    pub deepseek_enabled: Option<Retained<NSSwitch>>,
    pub deepseek_url: Option<Retained<NSTextField>>,
    pub deepseek_key: Option<Retained<NSTextField>>,
    pub deepseek_key_secure: Option<Retained<NSSecureTextField>>,
    pub deepseek_key_eye: Option<Retained<NSButton>>,
    pub deepseek_threshold: Option<Retained<NSStepper>>,
    pub deepseek_threshold_label: Option<Retained<NSTextField>>,
    pub opencode_enabled: Option<Retained<NSSwitch>>,
    pub opencode_url: Option<Retained<NSTextField>>,
    pub opencode_key: Option<Retained<NSTextField>>,
    pub opencode_key_secure: Option<Retained<NSSecureTextField>>,
    pub opencode_key_eye: Option<Retained<NSButton>>,
    // 查询
    pub timeout_stepper: Option<Retained<NSStepper>>,
    pub timeout_label: Option<Retained<NSTextField>>,
    pub interval_stepper: Option<Retained<NSStepper>>,
    pub interval_label: Option<Retained<NSTextField>>,
    pub rotation_stepper: Option<Retained<NSStepper>>,
    pub rotation_label: Option<Retained<NSTextField>>,
    // 通用
    pub display_mode_radio: Vec<Retained<NSButton>>,
    pub color_scheme_radio: Vec<Retained<NSButton>>,
    pub usage_scheme_radio: Vec<Retained<NSButton>>,
    pub data_mode_radio: Vec<Retained<NSButton>>,
    pub login_item_switch: Option<Retained<NSSwitch>>,
    pub login_item_status: Option<Retained<NSTextField>>,
    pub login_settings_button: Option<Retained<NSButton>>,
    // 状态区
    pub status_labels: Vec<Retained<NSTextField>>,
    pub legend_label: Option<Retained<NSTextField>>,
    // 底部
    pub quit_button: Option<Retained<NSButton>>,
    pub discard_button: Option<Retained<NSButton>>,
    pub refresh_button: Option<Retained<NSButton>>,
    pub save_button: Option<Retained<NSButton>>,
    /// 平台字段行容器（切换平台时显示/隐藏）
    pub zhipu_rows: Vec<Retained<NSView>>,
    pub deepseek_rows: Vec<Retained<NSView>>,
    pub opencode_rows: Vec<Retained<NSView>>,
    /// 每个平台的 API Key 是否以明文显示
    pub key_visible: std::cell::Cell<[bool; 3]>,
    // 动态布局（切换平台时调整卡片 1 高度与其下方内容位置）
    pub doc_view: Option<Retained<DocView>>,
    pub below_view: Option<Retained<DocView>>,
    pub platform_card_index: usize,
    pub platform_card_top: f64,
    pub below_base_top: f64,
    pub below_height: f64,
}

impl ConfigControls {
    pub fn new() -> Self {
        Self::default()
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ConfigFormIvars]
    struct ConfigController;

    unsafe impl NSObjectProtocol for ConfigController {}

    impl ConfigController {
        #[unsafe(method(platformChanged:))]
        fn platform_changed(&self, sender: &NSSegmentedControl) {
            let index = sender.selectedSegment();
            let platform = match index {
                0 => Platform::Zhipu,
                1 => Platform::DeepSeek,
                _ => Platform::OpenCodeGo,
            };
            *self.ivars().selected_platform.borrow_mut() = platform;
            self.apply_platform_switch();
        }

        #[unsafe(method(saveClicked:))]
        fn save_clicked(&self, _sender: &AnyObject) {
            self.collect_draft();
            let ctx = &self.ivars().ctx;
            let draft = self.ivars().draft.borrow().clone();
            ctx.state.borrow_mut().apply(draft);
            self.refresh_status_labels();
            self.update_legend();
        }

        #[unsafe(method(discardClicked:))]
        fn discard_clicked(&self, _sender: &AnyObject) {
            let config = self.ivars().ctx.state.borrow().config.clone();
            *self.ivars().draft.borrow_mut() = config.clone();
            self.load_controls_from_draft();
        }

        #[unsafe(method(refreshClicked:))]
        fn refresh_clicked(&self, _sender: &AnyObject) {
            self.ivars().ctx.state.borrow_mut().refresh();
            self.refresh_status_labels();
        }

        #[unsafe(method(quitClicked:))]
        fn quit_clicked(&self, _sender: &AnyObject) {
            let ctx = &self.ivars().ctx;
            let cb = ctx.quit.borrow_mut().take();
            if let Some(mut cb) = cb {
                cb();
                *ctx.quit.borrow_mut() = Some(cb);
            }
        }

        #[unsafe(method(timeoutChanged:))]
        fn timeout_changed(&self, sender: &NSStepper) {
            let value = sender.integerValue() as i64;
            self.ivars().draft.borrow_mut().timeout_seconds = value;
            if let Some(label) = &self.ivars().controls.borrow().timeout_label {
                label.setStringValue(&NSString::from_str(&format!("超时时间：{} 秒", value)));
            }
        }

        #[unsafe(method(intervalChanged:))]
        fn interval_changed(&self, sender: &NSStepper) {
            let value = sender.integerValue() as i64;
            self.ivars().draft.borrow_mut().interval_minutes = value;
            if let Some(label) = &self.ivars().controls.borrow().interval_label {
                let suffix = if value == 0 { "（不自动查询）" } else { "" };
                label.setStringValue(&NSString::from_str(&format!(
                    "自动查询间隔：{} 分钟{}",
                    value, suffix
                )));
            }
        }

        #[unsafe(method(rotationChanged:))]
        fn rotation_changed(&self, sender: &NSStepper) {
            let value = sender.integerValue() as i64;
            self.ivars().draft.borrow_mut().rotation_seconds = value;
            if let Some(label) = &self.ivars().controls.borrow().rotation_label {
                let suffix = if value == 0 { "（不轮询，固定显示第一个启用平台）" } else { "" };
                label.setStringValue(&NSString::from_str(&format!(
                    "轮询间隔：{} 秒{}",
                    value, suffix
                )));
            }
        }

        #[unsafe(method(thresholdChanged:))]
        fn threshold_changed(&self, sender: &NSStepper) {
            let value = sender.doubleValue();
            self.ivars().draft.borrow_mut().deepseek.low_balance_threshold = value;
            if let Some(label) = &self.ivars().controls.borrow().deepseek_threshold_label {
                label.setStringValue(&NSString::from_str(&format!(
                    "低余额阈值：{}",
                    format_threshold(value)
                )));
            }
        }

        #[unsafe(method(displayModeChanged:))]
        fn display_mode_changed(&self, sender: &NSButton) {
            let tag = sender.tag();
            let mode = if tag == 0 {
                StatusBarDisplayMode::Normal
            } else {
                StatusBarDisplayMode::Minimal
            };
            self.ivars().draft.borrow_mut().display_mode = mode;
            self.sync_radio_group(&self.ivars().controls.borrow().display_mode_radio, tag);
            self.update_legend();
        }

        #[unsafe(method(colorSchemeChanged:))]
        fn color_scheme_changed(&self, sender: &NSButton) {
            let tag = sender.tag();
            let scheme = if tag == 0 {
                ColorDisplayScheme::Usage
            } else {
                ColorDisplayScheme::Progress
            };
            self.ivars().draft.borrow_mut().color_display_scheme = scheme;
            self.sync_radio_group(&self.ivars().controls.borrow().color_scheme_radio, tag);
            self.update_legend();
        }

        #[unsafe(method(usageSchemeChanged:))]
        fn usage_scheme_changed(&self, sender: &NSButton) {
            let tag = sender.tag();
            let scheme = if tag == 0 {
                UsageDisplayScheme::Used
            } else {
                UsageDisplayScheme::Remaining
            };
            self.ivars().draft.borrow_mut().usage_display_scheme = scheme;
            self.sync_radio_group(&self.ivars().controls.borrow().usage_scheme_radio, tag);
            self.update_legend();
        }

        #[unsafe(method(dataModeChanged:))]
        fn data_mode_changed(&self, sender: &NSButton) {
            let tag = sender.tag();
            let mode = if tag == 0 {
                DataDisplayMode::Text
            } else {
                DataDisplayMode::Chart
            };
            self.ivars().draft.borrow_mut().data_display_mode = mode;
            self.sync_radio_group(&self.ivars().controls.borrow().data_mode_radio, tag);
            self.update_legend();
        }

        #[unsafe(method(loginItemToggled:))]
        fn login_item_toggled(&self, sender: &NSSwitch) {
            let enabled = sender.state() == NSControlStateValueOn;
            crate::login_item::set_enabled(enabled);
            self.refresh_login_item_status();
        }

        #[unsafe(method(platformEnableToggled:))]
        fn platform_enable_toggled(&self, _sender: &NSSwitch) {
            // 状态在保存时由 collect_draft 读取，无需即时处理
        }

        #[unsafe(method(openLoginSettings:))]
        fn open_login_settings(&self, _sender: &AnyObject) {
            crate::login_item::open_system_settings();
        }

        #[unsafe(method(toggleKeyVisibility:))]
        fn toggle_key_visibility(&self, sender: &NSButton) {
            let tag = sender.tag();
            let controls = self.ivars().controls.borrow();
            let (plain, secure, eye): (
                Option<&Retained<NSTextField>>,
                Option<&Retained<NSSecureTextField>>,
                Option<&Retained<NSButton>>,
            ) = match tag {
                0 => (
                    controls.zhipu_key.as_ref(),
                    controls.zhipu_key_secure.as_ref(),
                    controls.zhipu_key_eye.as_ref(),
                ),
                1 => (
                    controls.deepseek_key.as_ref(),
                    controls.deepseek_key_secure.as_ref(),
                    controls.deepseek_key_eye.as_ref(),
                ),
                _ => (
                    controls.opencode_key.as_ref(),
                    controls.opencode_key_secure.as_ref(),
                    controls.opencode_key_eye.as_ref(),
                ),
            };
            let (Some(plain), Some(secure), Some(eye)) = (plain, secure, eye) else {
                return;
            };
            let showing_plain = !plain.isHidden();
            if showing_plain {
                let value = plain.stringValue();
                secure.setStringValue(&value);
                plain.setHidden(true);
                secure.setHidden(false);
                eye.setImage(Some(&eye_image(false)));
                eye.setToolTip(Some(ns_string!("显示 API Key")));
                let mut v = controls.key_visible.get();
                v[tag as usize] = false;
                controls.key_visible.set(v);
            } else {
                let value = secure.stringValue();
                plain.setStringValue(&value);
                secure.setHidden(true);
                plain.setHidden(false);
                eye.setImage(Some(&eye_image(true)));
                eye.setToolTip(Some(ns_string!("隐藏 API Key")));
                let mut v = controls.key_visible.get();
                v[tag as usize] = true;
                controls.key_visible.set(v);
            }
        }
    }
);

impl ConfigController {
    fn new(mtm: MainThreadMarker, ctx: Rc<UiContext>) -> Retained<Self> {
        let state = ctx.state.borrow();
        let draft = state.config.clone();
        drop(state);
        let this = Self::alloc(mtm).set_ivars(ConfigFormIvars {
            ctx,
            draft: RefCell::new(draft),
            selected_platform: RefCell::new(Platform::Zhipu),
            controls: RefCell::new(ConfigControls::new()),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub fn load_controls_from_draft(&self) {
        let draft = self.ivars().draft.borrow().clone();
        let controls = self.ivars().controls.borrow();
        if let Some(cb) = &controls.zhipu_enabled {
            cb.setState(if draft.zhipu.enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        }
        if let Some(tf) = &controls.zhipu_url {
            tf.setStringValue(&NSString::from_str(&draft.zhipu.base_url));
        }
        if let Some(tf) = &controls.zhipu_key {
            tf.setStringValue(&NSString::from_str(&draft.zhipu.api_key));
        }
        if let Some(tf) = &controls.zhipu_key_secure {
            tf.setStringValue(&NSString::from_str(&draft.zhipu.api_key));
        }
        if let Some(cb) = &controls.deepseek_enabled {
            cb.setState(if draft.deepseek.enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        }
        if let Some(tf) = &controls.deepseek_url {
            tf.setStringValue(&NSString::from_str(&draft.deepseek.base_url));
        }
        if let Some(tf) = &controls.deepseek_key {
            tf.setStringValue(&NSString::from_str(&draft.deepseek.api_key));
        }
        if let Some(tf) = &controls.deepseek_key_secure {
            tf.setStringValue(&NSString::from_str(&draft.deepseek.api_key));
        }
        if let Some(stepper) = &controls.deepseek_threshold {
            stepper.setDoubleValue(draft.deepseek.low_balance_threshold);
        }
        if let Some(label) = &controls.deepseek_threshold_label {
            label.setStringValue(&NSString::from_str(&format!(
                "低余额阈值：{}",
                format_threshold(draft.deepseek.low_balance_threshold)
            )));
        }
        if let Some(cb) = &controls.opencode_enabled {
            cb.setState(if draft.opencode_go.enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        }
        if let Some(tf) = &controls.opencode_url {
            tf.setStringValue(&NSString::from_str(&draft.opencode_go.base_url));
        }
        if let Some(tf) = &controls.opencode_key {
            tf.setStringValue(&NSString::from_str(&draft.opencode_go.api_key));
        }
        if let Some(tf) = &controls.opencode_key_secure {
            tf.setStringValue(&NSString::from_str(&draft.opencode_go.api_key));
        }
        if let Some(stepper) = &controls.timeout_stepper {
            stepper.setIntegerValue(draft.timeout_seconds as isize);
        }
        if let Some(label) = &controls.timeout_label {
            label.setStringValue(&NSString::from_str(&format!("超时时间：{} 秒", draft.timeout_seconds)));
        }
        if let Some(stepper) = &controls.interval_stepper {
            stepper.setIntegerValue(draft.interval_minutes as isize);
        }
        if let Some(label) = &controls.interval_label {
            let suffix = if draft.interval_minutes == 0 { "（不自动查询）" } else { "" };
            label.setStringValue(&NSString::from_str(&format!(
                "自动查询间隔：{} 分钟{}",
                draft.interval_minutes, suffix
            )));
        }
        if let Some(stepper) = &controls.rotation_stepper {
            stepper.setIntegerValue(draft.rotation_seconds as isize);
        }
        if let Some(label) = &controls.rotation_label {
            let suffix = if draft.rotation_seconds == 0 { "（不轮询，固定显示第一个启用平台）" } else { "" };
            label.setStringValue(&NSString::from_str(&format!(
                "轮询间隔：{} 秒{}",
                draft.rotation_seconds, suffix
            )));
        }
        let dm_tag = match draft.display_mode {
            StatusBarDisplayMode::Normal => 0,
            StatusBarDisplayMode::Minimal => 1,
        };
        self.sync_radio_group(&controls.display_mode_radio, dm_tag);
        let cs_tag = match draft.color_display_scheme {
            ColorDisplayScheme::Usage => 0,
            ColorDisplayScheme::Progress => 1,
        };
        self.sync_radio_group(&controls.color_scheme_radio, cs_tag);
        let us_tag = match draft.usage_display_scheme {
            UsageDisplayScheme::Used => 0,
            UsageDisplayScheme::Remaining => 1,
        };
        self.sync_radio_group(&controls.usage_scheme_radio, us_tag);
        let data_tag = match draft.data_display_mode {
            DataDisplayMode::Text => 0,
            DataDisplayMode::Chart => 1,
        };
        self.sync_radio_group(&controls.data_mode_radio, data_tag);
        drop(controls);
        self.update_legend();
    }

    fn collect_draft(&self) {
        let controls = self.ivars().controls.borrow();
        let mut draft = self.ivars().draft.borrow_mut();
        if let Some(cb) = &controls.zhipu_enabled {
            draft.zhipu.enabled = cb.state() == NSControlStateValueOn;
        }
        if let Some(tf) = &controls.zhipu_url {
            draft.zhipu.base_url = tf.stringValue().to_string();
        }
        if let Some(tf) = active_key_field(controls.zhipu_key.as_ref(), controls.zhipu_key_secure.as_ref()) {
            draft.zhipu.api_key = tf.stringValue().to_string();
        }
        if let Some(cb) = &controls.deepseek_enabled {
            draft.deepseek.enabled = cb.state() == NSControlStateValueOn;
        }
        if let Some(tf) = &controls.deepseek_url {
            draft.deepseek.base_url = tf.stringValue().to_string();
        }
        if let Some(tf) = active_key_field(controls.deepseek_key.as_ref(), controls.deepseek_key_secure.as_ref()) {
            draft.deepseek.api_key = tf.stringValue().to_string();
        }
        if let Some(stepper) = &controls.deepseek_threshold {
            draft.deepseek.low_balance_threshold = stepper.doubleValue();
        }
        if let Some(cb) = &controls.opencode_enabled {
            draft.opencode_go.enabled = cb.state() == NSControlStateValueOn;
        }
        if let Some(tf) = &controls.opencode_url {
            draft.opencode_go.base_url = tf.stringValue().to_string();
        }
        if let Some(tf) = active_key_field(controls.opencode_key.as_ref(), controls.opencode_key_secure.as_ref()) {
            draft.opencode_go.api_key = tf.stringValue().to_string();
        }
        if let Some(stepper) = &controls.timeout_stepper {
            draft.timeout_seconds = stepper.integerValue() as i64;
        }
        if let Some(stepper) = &controls.interval_stepper {
            draft.interval_minutes = stepper.integerValue() as i64;
        }
        if let Some(stepper) = &controls.rotation_stepper {
            draft.rotation_seconds = stepper.integerValue() as i64;
        }
    }

    fn sync_radio_group(&self, group: &[Retained<NSButton>], tag: isize) {
        for button in group {
            button.setState(if button.tag() == tag {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }
    }

    fn apply_platform_switch(&self) {
        let selected = *self.ivars().selected_platform.borrow();
        let controls = self.ivars().controls.borrow();
        for view in &controls.zhipu_rows {
            view.setHidden(selected != Platform::Zhipu);
        }
        for view in &controls.deepseek_rows {
            view.setHidden(selected != Platform::DeepSeek);
        }
        for view in &controls.opencode_rows {
            view.setHidden(selected != Platform::OpenCodeGo);
        }
        // API Key 明文/密文框：按可见状态与平台选中状态恢复隐藏
        let kv = controls.key_visible.get();
        let apply_key = |plain: Option<&Retained<NSTextField>>,
                         secure: Option<&Retained<NSSecureTextField>>,
                         is_selected: bool,
                         visible: bool| {
            if let Some(p) = plain {
                p.setHidden(!is_selected || !visible);
            }
            if let Some(s) = secure {
                s.setHidden(!is_selected || visible);
            }
        };
        apply_key(
            controls.zhipu_key.as_ref(),
            controls.zhipu_key_secure.as_ref(),
            selected == Platform::Zhipu,
            kv[0],
        );
        apply_key(
            controls.deepseek_key.as_ref(),
            controls.deepseek_key_secure.as_ref(),
            selected == Platform::DeepSeek,
            kv[1],
        );
        apply_key(
            controls.opencode_key.as_ref(),
            controls.opencode_key_secure.as_ref(),
            selected == Platform::OpenCodeGo,
            kv[2],
        );
        // 动态调整平台卡片高度与下方内容位置（DeepSeek 多一行低余额阈值）
        let extra = if selected == Platform::DeepSeek { 38.0 } else { 0.0 };
        let card_h = 155.0 + extra;
        if let Some(doc) = &controls.doc_view {
            doc.set_item_height(controls.platform_card_index, card_h);
            let below_top = controls.platform_card_top + card_h + 24.0;
            if let Some(below) = &controls.below_view {
                below.setFrameOrigin(CGPoint::new(0.0, below_top));
            }
            let total_h = below_top + controls.below_height + 8.0;
            let width = doc.frame().size.width;
            doc.setFrame(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width, total_h)));
        }
    }

    fn refresh_status_labels(&self) {
        let state = self.ivars().ctx.state.borrow();
        let controls = self.ivars().controls.borrow();
        let mut index = 0usize;
        for platform in Platform::ALL {
            if !state.config.is_platform_enabled(platform) {
                continue;
            }
            let Some(label) = controls.status_labels.get(index) else {
                break;
            };
            let text = platform_status_text(&state, platform);
            label.setStringValue(&NSString::from_str(&text));
            let has_error = state.error_for(platform).is_some();
            let color = if has_error { red_color() } else { secondary_label_color() };
            label.setTextColor(Some(&color));
            index += 1;
        }
    }

    fn refresh_login_item_status(&self) {
        let (enabled, requires_approval, last_error) = crate::login_item::status();
        let controls = self.ivars().controls.borrow();
        if let Some(switch) = &controls.login_item_switch {
            switch.setState(if enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        }
        if let Some(label) = &controls.login_item_status {
            let text = if let Some(err) = last_error {
                format!("⚠ {}", err)
            } else if requires_approval {
                "登录项待系统允许".to_string()
            } else {
                String::new()
            };
            label.setStringValue(&NSString::from_str(&text));
            label.setHidden(text.is_empty());
        }
        if let Some(button) = &controls.login_settings_button {
            button.setHidden(!requires_approval);
        }
    }

    fn update_legend(&self) {
        let draft = self.ivars().draft.borrow().clone();
        let controls = self.ivars().controls.borrow();
        if let Some(label) = &controls.legend_label {
            label.setStringValue(&NSString::from_str(&build_legend(&draft)));
        }
    }
}

fn active_key_field<'a>(
    plain: Option<&'a Retained<NSTextField>>,
    secure: Option<&'a Retained<NSSecureTextField>>,
) -> Option<&'a NSTextField> {
    if let Some(plain) = plain {
        if !plain.isHidden() {
            return Some(plain);
        }
    }
    secure.map(|s| s.as_ref() as &NSTextField)
}

fn format_threshold(value: f64) -> String {
    if (value - value.round()).abs() < 0.005 {
        format!("{}", value.round() as i64)
    } else {
        format!("{:.2}", value)
    }
}

fn platform_status_text(state: &AppState, platform: Platform) -> String {
    if let Some(error) = state.error_for(platform) {
        return format!("{}：{}", platform.display_name(), error);
    }
    if let Some(update) = state.update_for(platform) {
        let local = update.with_timezone(&chrono::Local);
        return format!(
            "{}：上次更新 {}",
            platform.display_name(),
            local.format("%H:%M:%S")
        );
    }
    format!("{}：尚未查询", platform.display_name())
}

/// 状态区说明文字，随显示模式与所选方案变化
fn build_legend(draft: &Config) -> String {
    let usage_word = match draft.usage_display_scheme {
        UsageDisplayScheme::Used => "已使用",
        UsageDisplayScheme::Remaining => "剩余",
    };
    let color_legend = match draft.color_display_scheme {
        ColorDisplayScheme::Usage => "按用量显示：已使用百分比 ≤30% 绿色，30%–70% 蓝色，>70% 红色。",
        ColorDisplayScheme::Progress => "按进度显示：按当前消耗速率推算周期结束时的用量配色，≤80% 绿色，80%–100% 蓝色，>100% 红色（窗口进行不足 10% 时按 10% 估算速率）。",
    };
    let data_word = match draft.data_display_mode {
        DataDisplayMode::Chart => "图表（环形仪表盘）",
        DataDisplayMode::Text => "文本",
    };
    match draft.display_mode {
        StatusBarDisplayMode::Normal => {
            let mut text = format!(
                "菜单栏轮播显示已启用平台：图标 + 彩点 + 数值，宽度固定为最宽帧；\n轮询间隔 {} 秒（0 = 固定显示第一个启用平台）。\n",
                draft.rotation_seconds
            );
            text.push_str(&format!(
                "智谱AI：上下两行为 5 小时与周用量，百分比数字为{}百分比。{}",
                usage_word, color_legend
            ));
            text.push_str("\nDeepSeek：显示账户余额，配色为余额 ≤ 低余额阈值 红色、≤ 3×阈值 蓝色、其余绿色。");
            text.push_str(&format!(
                "\nOpenCode Go：上下两行为 5 小时与周用量，百分比数字为{}百分比，月额度见下拉「用量详情」。{}",
                usage_word, color_legend
            ));
            text.push_str(&format!(
                "\n菜单栏下拉「用量详情」当前以{}方式展示。",
                data_word
            ));
            text
        }
        StatusBarDisplayMode::Minimal => {
            let mut text = format!(
                "菜单栏仅显示图标（简约模式），多平台时按轮询间隔 {} 秒轮播图标（0 = 固定第一个启用平台），宽度固定为最宽帧。\n",
                draft.rotation_seconds
            );
            text.push_str(&format!("智谱AI：图标颜色同 5 小时额度彩点，{}", color_legend));
            text.push_str("\nDeepSeek：图标颜色同余额彩点，余额 ≤ 低余额阈值 红色、≤ 3×阈值 蓝色、其余绿色。");
            text.push_str("\nOpenCode Go：图标颜色同 5 小时额度彩点。");
            text.push_str(&format!(
                "\n详细数值（百分比、积分、状态、重置时间、余额拆分）见菜单栏下拉「用量详情」（当前为{}展示），其中百分比数字由「用量显示方案」决定。",
                data_word
            ));
            text
        }
    }
}

// MARK: - 控件构造辅助

fn label(text: &str, font: Retained<objc2_app_kit::NSFont>, color: Retained<NSColor>) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().expect("main thread");
    let field = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    field.setFont(Some(&font));
    field.setTextColor(Some(&color));
    field
}

fn section_title(text: &str) -> Retained<NSTextField> {
    label(
        text,
        system_font_weight(13.0, unsafe { NSFontWeightSemibold }),
        label_color(),
    )
}

fn row_label(text: &str) -> Retained<NSTextField> {
    label(text, system_font(13.0), label_color())
}

fn text_field(text: &str, placeholder: &str) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().expect("main thread");
    let field = NSTextField::textFieldWithString(&NSString::from_str(text), mtm);
    field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
    field
}

fn secure_field(text: &str, placeholder: &str) -> Retained<NSSecureTextField> {
    let mtm = MainThreadMarker::new().expect("main thread");
    let field = NSSecureTextField::initWithFrame(
        NSSecureTextField::alloc(mtm),
        CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(200.0, 22.0)),
    );
    field.setStringValue(&NSString::from_str(text));
    field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
    field
}

fn eye_image(visible: bool) -> Retained<NSImage> {
    let name = if visible { "eye.slash" } else { "eye" };
    let base = unsafe {
        NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
    };
    if let Some(base) = base {
        let config = unsafe {
            NSImageSymbolConfiguration::configurationWithPointSize_weight(
                12.0,
                unsafe { NSFontWeightMedium },
            )
        };
        if let Some(img) = unsafe { base.imageWithSymbolConfiguration(&config) } {
            return img;
        }
        return base;
    }
    unsafe { NSImage::initWithSize(NSImage::alloc(), CGSize::new(12.0, 12.0)) }
}

fn make_eye_button(mtm: MainThreadMarker, controller: &ConfigController, tag: isize) -> Retained<NSButton> {
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            ns_string!(""),
            Some(controller),
            Some(sel!(toggleKeyVisibility:)),
            mtm,
        )
    };
    button.setBordered(false);
    button.setImagePosition(NSCellImagePosition::ImageOnly);
    button.setTag(tag);
    button.setImage(Some(&eye_image(false)));
    button.setContentTintColor(Some(&secondary_label_color()));
    button.setToolTip(Some(ns_string!("显示 API Key")));
    button
}

/// 测量多行文本的高度
fn measure_text_height(text: &str, font: &objc2_app_kit::NSFont, width: f64) -> f64 {
    let attrs = crate::drawing::text_attributes(font, &secondary_label_color(), None);
    let s = NSString::from_str(text);
    let rect: CGRect = unsafe {
        msg_send![
            &*s,
            boundingRectWithSize: CGSize::new(width, 10000.0),
            options: 1usize,
            attributes: &*attrs,
            context: std::ptr::null_mut::<AnyObject>()
        ]
    };
    rect.size.height.ceil().max(16.0)
}

// MARK: - 构建配置窗口

pub fn build_config_window(ctx: Rc<UiContext>) -> Retained<NSWindow> {
    let mtm = MainThreadMarker::new().expect("main thread");
    let controller = ConfigController::new(mtm, ctx.clone());

    let window_w = 520.0f64;
    let window_h = 740.0f64;

    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            CGRect::new(CGPoint::new(120.0, 120.0), CGSize::new(window_w, window_h)),
            objc2_app_kit::NSWindowStyleMask::Titled
                | objc2_app_kit::NSWindowStyleMask::Closable
                | objc2_app_kit::NSWindowStyleMask::Miniaturizable
                | objc2_app_kit::NSWindowStyleMask::Resizable,
            objc2_app_kit::NSBackingStoreType::Buffered,
            false,
        )
    };
    window.setTitle(&NSString::from_str("T·量"));
    unsafe { window.setReleasedWhenClosed(false) };
    window.setContentMinSize(CGSize::new(520.0, 520.0));
    window.setContentSize(CGSize::new(window_w, window_h));
    let window_bg = unsafe { NSColor::underPageBackgroundColor() };
    window.setBackgroundColor(Some(&window_bg));

    let content = window.contentView().expect("content view");
    let content_frame = content.frame();
    let content_h = content_frame.size.height;

    // ===== 底部操作栏 =====
    let bottom_bar_h = 52.0f64;

    let quit_button = unsafe {
        let b = NSButton::buttonWithTitle_target_action(
            ns_string!("退出T·量"),
            Some(&controller),
            Some(sel!(quitClicked:)),
            mtm,
        );
        b.setBezelStyle(NSBezelStyle::Rounded);
        let keys: [&objc2_foundation::NSAttributedStringKey; 2] = unsafe {
            [objc2_app_kit::NSFontAttributeName, objc2_app_kit::NSForegroundColorAttributeName]
        };
        let quit_font = system_font(13.0);
        let quit_color = red_color();
        let font: &AnyObject = quit_font.as_ref();
        let color: &AnyObject = quit_color.as_ref();
        let attrs_dict = objc2_foundation::NSDictionary::from_slices(&keys, &[font, color]);
        let attr = objc2_foundation::NSAttributedString::new_with_attributes(
            ns_string!("退出T·量"),
            &attrs_dict,
        );
        b.setAttributedTitle(&attr);
        b.sizeToFit();
        let size = b.frame().size;
        b.setFrame(CGRect::new(
            CGPoint::new(16.0, (bottom_bar_h - size.height) / 2.0),
            size,
        ));
        b.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMaxXMargin);
        b
    };
    content.addSubview(&quit_button);

    let discard_button = unsafe {
        let b = NSButton::buttonWithTitle_target_action(
            ns_string!("放弃更改"),
            Some(&controller),
            Some(sel!(discardClicked:)),
            mtm,
        );
        b.setBezelStyle(NSBezelStyle::Rounded);
        b.sizeToFit();
        b
    };
    let refresh_button = unsafe {
        let b = NSButton::buttonWithTitle_target_action(
            ns_string!("立即刷新"),
            Some(&controller),
            Some(sel!(refreshClicked:)),
            mtm,
        );
        b.setBezelStyle(NSBezelStyle::Rounded);
        b.sizeToFit();
        b
    };
    let save_button = unsafe {
        let b = NSButton::buttonWithTitle_target_action(
            ns_string!("保存并刷新"),
            Some(&controller),
            Some(sel!(saveClicked:)),
            mtm,
        );
        b.setBezelStyle(NSBezelStyle::Rounded);
        b.sizeToFit();
        b.setKeyEquivalent(ns_string!("\r"));
        b
    };
    {
        let mut x = window_w - 16.0;
        for b in [&save_button, &refresh_button, &discard_button] {
            let size = b.frame().size;
            x -= size.width;
            b.setFrame(CGRect::new(
                CGPoint::new(x, (bottom_bar_h - size.height) / 2.0),
                size,
            ));
            b.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
            content.addSubview(b);
            x -= 8.0;
        }
    }

    let hairline = HairlineView::new(
        mtm,
        CGRect::new(CGPoint::new(0.0, bottom_bar_h), CGSize::new(window_w, 1.0)),
    );
    hairline.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    content.addSubview(&hairline);

    // ===== 滚动区 =====
    let scroll = NSScrollView::initWithFrame(
        NSScrollView::alloc(mtm),
        CGRect::new(
            CGPoint::new(0.0, bottom_bar_h + 1.0),
            CGSize::new(window_w, content_h - bottom_bar_h - 1.0),
        ),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setDrawsBackground(false);
    scroll.setBorderType(objc2_app_kit::NSBorderType::NoBorder);
    scroll.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );

    let doc_view = DocView::new(
        mtm,
        CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(window_w, 1200.0)),
    );
    doc_view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    scroll.setDocumentView(Some(&doc_view));
    content.addSubview(&scroll);

    // 布局常量（flipped 文档坐标）：窗口 520 宽
    let label_x = 30.0f64;
    let right_edge = 490.0f64;
    let draft = ctx.state.borrow().config.clone();

    let add_label = |view: &NSTextField, x: f64, top: f64, w: f64, h: f64| {
        view.setFrame(CGRect::new(CGPoint::new(x, top), CGSize::new(w, h)));
        doc_view.addSubview(view);
    };

    // ===== 平台卡片 =====
    let mut y = 20.0f64;
    let header1 = section_title("平台配置");
    add_label(&header1, label_x, y, 300.0, 18.0);
    y += 18.0 + 14.0;
    let card1_top = y;

    // 行 1：平台 segmented
    {
        let row_top = y;
        let lbl = row_label("平台");
        add_label(&lbl, label_x, row_top + 10.0, 60.0, 18.0);
        let labels = NSArray::from_retained_slice(&[
            NSString::from_str("智谱AI"),
            NSString::from_str("DeepSeek"),
            NSString::from_str("OpenCode Go"),
        ]);
        let segments = unsafe {
            NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                &labels,
                NSSegmentSwitchTracking::SelectOne,
                Some(&controller),
                Some(sel!(platformChanged:)),
                mtm,
            )
        };
        segments.setSegmentStyle(NSSegmentStyle::Rounded);
        segments.setSegmentDistribution(NSSegmentDistribution::FillEqually);
        segments.setSelectedSegment(0);
        let seg_x = 76.0;
        segments.setFrame(CGRect::new(
            CGPoint::new(seg_x, row_top + 7.0),
            CGSize::new(right_edge - seg_x, 26.0),
        ));
        segments.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        doc_view.addSubview(&segments);
        controller.ivars().controls.borrow_mut().platform_segments = Some(segments);
        y += 39.0;
        doc_view.add_item(DocItem::Sep { y });
    }

    // 平台字段（三套字段重叠在相同行位置，按选中平台显示/隐藏）
    let mut zhipu_rows: Vec<Retained<NSView>> = Vec::new();
    let mut deepseek_rows: Vec<Retained<NSView>> = Vec::new();
    let mut opencode_rows: Vec<Retained<NSView>> = Vec::new();

    let mut zhipu_enabled_ctrl: Option<Retained<NSSwitch>> = None;
    let mut zhipu_url_ctrl: Option<Retained<NSTextField>> = None;
    let mut zhipu_key_ctrl: Option<Retained<NSTextField>> = None;
    let mut zhipu_key_secure_ctrl: Option<Retained<NSSecureTextField>> = None;
    let mut zhipu_key_eye_ctrl: Option<Retained<NSButton>> = None;
    let mut deepseek_enabled_ctrl: Option<Retained<NSSwitch>> = None;
    let mut deepseek_url_ctrl: Option<Retained<NSTextField>> = None;
    let mut deepseek_key_ctrl: Option<Retained<NSTextField>> = None;
    let mut deepseek_key_secure_ctrl: Option<Retained<NSSecureTextField>> = None;
    let mut deepseek_key_eye_ctrl: Option<Retained<NSButton>> = None;
    let mut deepseek_threshold_ctrl: Option<Retained<NSStepper>> = None;
    let mut deepseek_threshold_label_ctrl: Option<Retained<NSTextField>> = None;
    let mut opencode_enabled_ctrl: Option<Retained<NSSwitch>> = None;
    let mut opencode_url_ctrl: Option<Retained<NSTextField>> = None;
    let mut opencode_key_ctrl: Option<Retained<NSTextField>> = None;
    let mut opencode_key_secure_ctrl: Option<Retained<NSSecureTextField>> = None;
    let mut opencode_key_eye_ctrl: Option<Retained<NSButton>> = None;

    // 记录三行位置
    let row_enabled_top = y;
    let row_url_top = y + 38.0;
    let row_key_top = y + 38.0 + 40.0;
    let row_extra_top = row_key_top + 38.0;

    // 行内公共标签
    {
        let lbl_enabled = row_label("启用此平台");
        add_label(&lbl_enabled, label_x, row_enabled_top + 9.0, 150.0, 18.0);
        let lbl_url = row_label("请求地址");
        add_label(&lbl_url, label_x, row_url_top + 11.0, 100.0, 18.0);
        let lbl_key = row_label("API Key");
        add_label(&lbl_key, label_x, row_key_top + 10.0, 100.0, 18.0);
    }

    // 三平台字段生成
    let mut add_platform_fields = |platform: Platform,
                                   rows: &mut Vec<Retained<NSView>>,
                                   enabled_out: &mut Option<Retained<NSSwitch>>,
                                   url_out: &mut Option<Retained<NSTextField>>,
                                   key_out: &mut Option<Retained<NSTextField>>,
                                   key_secure_out: &mut Option<Retained<NSSecureTextField>>,
                                   key_eye_out: &mut Option<Retained<NSButton>>,
                                   threshold_out: &mut Option<Retained<NSStepper>>,
                                   threshold_label_out: &mut Option<Retained<NSTextField>>| {
        let (enabled_val, url_val, key_val) = match platform {
            Platform::Zhipu => (draft.zhipu.enabled, draft.zhipu.base_url.clone(), draft.zhipu.api_key.clone()),
            Platform::DeepSeek => (draft.deepseek.enabled, draft.deepseek.base_url.clone(), draft.deepseek.api_key.clone()),
            Platform::OpenCodeGo => (draft.opencode_go.enabled, draft.opencode_go.base_url.clone(), draft.opencode_go.api_key.clone()),
        };
        let is_selected = platform == Platform::Zhipu;
        let switch = NSSwitch::initWithFrame(
            NSSwitch::alloc(mtm),
            CGRect::new(
                CGPoint::new(right_edge - 40.0, row_enabled_top + 5.0),
                CGSize::new(40.0, 24.0),
            ),
        );
        switch.setState(if enabled_val { NSControlStateValueOn } else { NSControlStateValueOff });
        switch.setTag(platform.index() as isize);
        unsafe {
            switch.setTarget(Some(&controller));
            switch.setAction(Some(sel!(platformEnableToggled:)));
        }
        switch.setHidden(!is_selected);
        switch.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        doc_view.addSubview(&switch);
        rows.push(switch.clone().into_super().into_super());
        *enabled_out = Some(switch);

        let url_placeholder = match platform {
            Platform::DeepSeek => crate::config::DeepSeekConfig::DEFAULT_BASE_URL,
            Platform::OpenCodeGo => crate::config::OpenCodeGoConfig::DEFAULT_BASE_URL,
            Platform::Zhipu => "https://example.com/api/limit",
        };
        let url = text_field(&url_val, url_placeholder);
        let field_x = 102.0;
        let field_w = right_edge - field_x;
        url.setFrame(CGRect::new(CGPoint::new(field_x, row_url_top + 9.0), CGSize::new(field_w, 22.0)));
        url.setHidden(!is_selected);
        url.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        doc_view.addSubview(&url);
        rows.push(url.clone().into_super().into_super());
        *url_out = Some(url);

        let key_x = 226.0;
        let eye_w = 22.0;
        let key_w = right_edge - key_x - eye_w - 4.0;
        let placeholder = "留空则不携带 Authorization 请求头";
        let key = text_field(&key_val, placeholder);
        key.setFrame(CGRect::new(CGPoint::new(key_x, row_key_top + 8.0), CGSize::new(key_w, 22.0)));
        key.setHidden(true);
        key.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        doc_view.addSubview(&key);
        rows.push(key.clone().into_super().into_super());

        let key_secure = secure_field(&key_val, placeholder);
        key_secure.setFrame(CGRect::new(CGPoint::new(key_x, row_key_top + 8.0), CGSize::new(key_w, 22.0)));
        key_secure.setHidden(true);
        key_secure.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        doc_view.addSubview(&key_secure);
        rows.push(key_secure.clone().into_super().into_super().into_super());

        let eye = make_eye_button(mtm, &controller, platform.index() as isize);
        eye.setFrame(CGRect::new(
            CGPoint::new(right_edge - eye_w, row_key_top + 8.0),
            CGSize::new(eye_w, 22.0),
        ));
        eye.setHidden(!is_selected);
        eye.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        doc_view.addSubview(&eye);
        rows.push(eye.clone().into_super().into_super());

        *key_out = Some(key);
        *key_secure_out = Some(key_secure);
        *key_eye_out = Some(eye);

        if platform == Platform::DeepSeek {
            let th_label = row_label(&format!(
                "低余额阈值：{}",
                format_threshold(draft.deepseek.low_balance_threshold)
            ));
            th_label.setFrame(CGRect::new(
                CGPoint::new(label_x, row_extra_top + 9.0),
                CGSize::new(260.0, 18.0),
            ));
            th_label.setHidden(!is_selected);
            doc_view.addSubview(&th_label);
            rows.push(th_label.clone().into_super().into_super());

            let stepper = NSStepper::initWithFrame(
                NSStepper::alloc(mtm),
                CGRect::new(
                    CGPoint::new(right_edge - 19.0, row_extra_top + 5.0),
                    CGSize::new(19.0, 26.0),
                ),
            );
            stepper.setMinValue(0.0);
            stepper.setMaxValue(10000.0);
            stepper.setIncrement(1.0);
            stepper.setDoubleValue(draft.deepseek.low_balance_threshold);
            unsafe {
                stepper.setTarget(Some(&controller));
                stepper.setAction(Some(sel!(thresholdChanged:)));
            }
            stepper.setHidden(!is_selected);
            stepper.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
            doc_view.addSubview(&stepper);
            rows.push(stepper.clone().into_super().into_super());
            *threshold_out = Some(stepper);
            *threshold_label_out = Some(th_label);
        }
    };

    add_platform_fields(
        Platform::Zhipu,
        &mut zhipu_rows,
        &mut zhipu_enabled_ctrl,
        &mut zhipu_url_ctrl,
        &mut zhipu_key_ctrl,
        &mut zhipu_key_secure_ctrl,
        &mut zhipu_key_eye_ctrl,
        &mut None,
        &mut None,
    );
    add_platform_fields(
        Platform::DeepSeek,
        &mut deepseek_rows,
        &mut deepseek_enabled_ctrl,
        &mut deepseek_url_ctrl,
        &mut deepseek_key_ctrl,
        &mut deepseek_key_secure_ctrl,
        &mut deepseek_key_eye_ctrl,
        &mut deepseek_threshold_ctrl,
        &mut deepseek_threshold_label_ctrl,
    );
    add_platform_fields(
        Platform::OpenCodeGo,
        &mut opencode_rows,
        &mut opencode_enabled_ctrl,
        &mut opencode_url_ctrl,
        &mut opencode_key_ctrl,
        &mut opencode_key_secure_ctrl,
        &mut opencode_key_eye_ctrl,
        &mut None,
        &mut None,
    );

    // 平台卡片的行分隔线（行末）
    // y 为平台卡片顶部；行结构：39(平台) + 38(启用) + 40(URL) + 38(Key) = 155（DeepSeek 再加 38）
    doc_view.add_item(DocItem::Sep { y: card1_top + 39.0 + 38.0 });
    doc_view.add_item(DocItem::Sep { y: card1_top + 39.0 + 38.0 + 40.0 });
    doc_view.add_item(DocItem::Sep { y: card1_top + 39.0 + 38.0 + 40.0 + 38.0 });
    let platform_card_index = {
        let mut items = doc_view.ivars().items.borrow_mut();
        items.push(DocItem::Card {
            top: card1_top,
            height: 155.0,
        });
        items.len() - 1
    };
    let card1_bottom = card1_top + 155.0;
    let below_base_top = card1_bottom + 24.0;

    // ===== 下方内容容器（Section 2-4 放入独立 DocView，便于平台切换时整体下移）=====
    let below_view = DocView::new(
        mtm,
        CGRect::new(CGPoint::new(0.0, below_base_top), CGSize::new(window_w, 900.0)),
    );
    below_view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    doc_view.addSubview(&below_view);

    let mut y = 0.0f64;
    let add_label_below = |view: &NSTextField, x: f64, top: f64, w: f64, h: f64| {
        view.setFrame(CGRect::new(CGPoint::new(x, top), CGSize::new(w, h)));
        below_view.addSubview(view);
    };

    // ===== Section 2: 查询（全局）=====
    let header2 = section_title("查询（全局）");
    add_label_below(&header2, label_x, y, 300.0, 18.0);
    y += 18.0 + 14.0;
    let card2_top = y;
    let mut timeout_stepper_ctrl: Option<Retained<NSStepper>> = None;
    let mut timeout_label_ctrl: Option<Retained<NSTextField>> = None;
    let mut interval_stepper_ctrl: Option<Retained<NSStepper>> = None;
    let mut interval_label_ctrl: Option<Retained<NSTextField>> = None;
    let mut rotation_stepper_ctrl: Option<Retained<NSStepper>> = None;
    let mut rotation_label_ctrl: Option<Retained<NSTextField>> = None;
    {
        let row_top = y;
        let timeout_label = row_label(&format!("超时时间：{} 秒", draft.timeout_seconds));
        add_label_below(&timeout_label, label_x, row_top + 9.0, 260.0, 18.0);
        timeout_label_ctrl = Some(timeout_label);
        let stepper = NSStepper::initWithFrame(
            NSStepper::alloc(mtm),
            CGRect::new(CGPoint::new(right_edge - 19.0, row_top + 5.0), CGSize::new(19.0, 26.0)),
        );
        stepper.setMinValue(1.0);
        stepper.setMaxValue(600.0);
        stepper.setIncrement(1.0);
        stepper.setIntegerValue(draft.timeout_seconds as isize);
        unsafe {
            stepper.setTarget(Some(&controller));
            stepper.setAction(Some(sel!(timeoutChanged:)));
        }
        stepper.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        below_view.addSubview(&stepper);
        timeout_stepper_ctrl = Some(stepper);
        y += 36.0;
        below_view.add_item(DocItem::Sep { y });

        let row_top = y;
        let suffix = if draft.interval_minutes == 0 { "（不自动查询）" } else { "" };
        let interval_label = row_label(&format!("自动查询间隔：{} 分钟{}", draft.interval_minutes, suffix));
        add_label_below(&interval_label, label_x, row_top + 9.0, 360.0, 18.0);
        interval_label_ctrl = Some(interval_label);
        let stepper = NSStepper::initWithFrame(
            NSStepper::alloc(mtm),
            CGRect::new(CGPoint::new(right_edge - 19.0, row_top + 5.0), CGSize::new(19.0, 26.0)),
        );
        stepper.setMinValue(0.0);
        stepper.setMaxValue(1440.0);
        stepper.setIncrement(1.0);
        stepper.setIntegerValue(draft.interval_minutes as isize);
        unsafe {
            stepper.setTarget(Some(&controller));
            stepper.setAction(Some(sel!(intervalChanged:)));
        }
        stepper.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        below_view.addSubview(&stepper);
        interval_stepper_ctrl = Some(stepper);
        y += 36.0;
        below_view.add_item(DocItem::Sep { y });

        let row_top = y;
        let suffix = if draft.rotation_seconds == 0 { "（不轮询，固定显示第一个启用平台）" } else { "" };
        let rotation_label = row_label(&format!("轮询间隔：{} 秒{}", draft.rotation_seconds, suffix));
        add_label_below(&rotation_label, label_x, row_top + 9.0, 420.0, 18.0);
        rotation_label_ctrl = Some(rotation_label);
        let stepper = NSStepper::initWithFrame(
            NSStepper::alloc(mtm),
            CGRect::new(CGPoint::new(right_edge - 19.0, row_top + 5.0), CGSize::new(19.0, 26.0)),
        );
        stepper.setMinValue(0.0);
        stepper.setMaxValue(60.0);
        stepper.setIncrement(1.0);
        stepper.setIntegerValue(draft.rotation_seconds as isize);
        unsafe {
            stepper.setTarget(Some(&controller));
            stepper.setAction(Some(sel!(rotationChanged:)));
        }
        stepper.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        below_view.addSubview(&stepper);
        rotation_stepper_ctrl = Some(stepper);
        y += 36.0;
    }
    let card2_bottom = y;
    below_view.add_item(DocItem::Card { top: card2_top, height: card2_bottom - card2_top });
    y += 24.0;

    // ===== Section 3: 通用 =====
    let header3 = section_title("通用");
    add_label_below(&header3, label_x, y, 300.0, 18.0);
    y += 18.0 + 14.0;
    let card3_top = y;

    let mut display_mode_radios: Vec<Retained<NSButton>> = Vec::new();
    let mut color_scheme_radios: Vec<Retained<NSButton>> = Vec::new();
    let mut usage_scheme_radios: Vec<Retained<NSButton>> = Vec::new();
    let mut data_mode_radios: Vec<Retained<NSButton>> = Vec::new();

    // 显示模式（label 上，radio 竖排）
    {
        let block_top = y;
        let lbl = row_label("显示模式");
        add_label_below(&lbl, label_x, block_top + 7.0, 200.0, 18.0);
        for (i, mode) in StatusBarDisplayMode::ALL.iter().enumerate() {
            let b = unsafe {
                NSButton::radioButtonWithTitle_target_action(
                    &NSString::from_str(mode.display_name()),
                    Some(&controller),
                    Some(sel!(displayModeChanged:)),
                    mtm,
                )
            };
            b.setFont(Some(&system_font(13.0)));
            b.setTag(i as isize);
            b.setFrame(CGRect::new(
                CGPoint::new(label_x + 2.0, block_top + 26.0 + i as f64 * 20.0),
                CGSize::new(460.0, 18.0),
            ));
            below_view.addSubview(&b);
            display_mode_radios.push(b);
        }
        y += 74.0;
        below_view.add_item(DocItem::Sep { y });
    }

    let add_horizontal_radio_group = |title: &str,
                                      options: &[&str],
                                      tags: &[isize],
                                      action: objc2::runtime::Sel,
                                      y_cursor: &mut f64,
                                      doc: &DocView,
                                      controller: &ConfigController,
                                      mtm: MainThreadMarker|
     -> Vec<Retained<NSButton>> {
        let row_top = *y_cursor;
        let lbl = row_label(title);
        lbl.setFrame(CGRect::new(CGPoint::new(label_x, row_top + 9.0), CGSize::new(200.0, 18.0)));
        doc.addSubview(&lbl);
        let mut buttons: Vec<Retained<NSButton>> = Vec::new();
        for (opt, tag) in options.iter().zip(tags.iter()) {
            let b = unsafe {
                NSButton::radioButtonWithTitle_target_action(
                    &NSString::from_str(opt),
                    Some(controller),
                    Some(action),
                    mtm,
                )
            };
            b.setFont(Some(&system_font(13.0)));
            b.setTag(*tag);
            b.sizeToFit();
            buttons.push(b);
        }
        let mut x = right_edge;
        for b in buttons.iter().rev() {
            let size = b.frame().size;
            x -= size.width;
            b.setFrame(CGRect::new(CGPoint::new(x, row_top + 8.0), CGSize::new(size.width, 20.0)));
            b.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
            doc.addSubview(b);
            x -= 20.0;
        }
        *y_cursor += 37.0;
        doc.add_item(DocItem::Sep { y: *y_cursor });
        buttons
    };

    color_scheme_radios = add_horizontal_radio_group(
        "颜色显示方案",
        &["按用量显示", "按进度显示"],
        &[0, 1],
        sel!(colorSchemeChanged:),
        &mut y,
        &below_view,
        &controller,
        mtm,
    );
    usage_scheme_radios = add_horizontal_radio_group(
        "用量显示方案",
        &["已使用百分比", "剩余百分比"],
        &[0, 1],
        sel!(usageSchemeChanged:),
        &mut y,
        &below_view,
        &controller,
        mtm,
    );
    data_mode_radios = add_horizontal_radio_group(
        "数据展示方式",
        &["文本", "图表"],
        &[0, 1],
        sel!(dataModeChanged:),
        &mut y,
        &below_view,
        &controller,
        mtm,
    );

    let mut login_item_switch_ctrl: Option<Retained<NSSwitch>> = None;
    let mut login_item_status_ctrl: Option<Retained<NSTextField>> = None;
    let mut login_settings_button_ctrl: Option<Retained<NSButton>> = None;
    {
        let row_top = y;
        let lbl = row_label("登录时打开");
        add_label_below(&lbl, label_x, row_top + 9.0, 200.0, 18.0);
        let sw = NSSwitch::initWithFrame(
            NSSwitch::alloc(mtm),
            CGRect::new(CGPoint::new(right_edge - 40.0, row_top + 5.0), CGSize::new(40.0, 24.0)),
        );
        let (enabled, _, _) = crate::login_item::status();
        sw.setState(if enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        unsafe {
            sw.setTarget(Some(&controller));
            sw.setAction(Some(sel!(loginItemToggled:)));
        }
        sw.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        below_view.addSubview(&sw);
        login_item_switch_ctrl = Some(sw);
        let status = label("", system_font(11.0), objc2_app_kit::NSColor::systemOrangeColor());
        status.setFrame(CGRect::new(
            CGPoint::new(right_edge - 300.0, row_top + 9.0),
            CGSize::new(250.0, 18.0),
        ));
        status.setAlignment(NSTextAlignment::Right);
        status.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        below_view.addSubview(&status);
        login_item_status_ctrl = Some(status);
        let settings_btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                ns_string!("前往系统设置"),
                Some(&controller),
                Some(sel!(openLoginSettings:)),
                mtm,
            )
        };
        settings_btn.setBezelStyle(NSBezelStyle::Rounded);
        settings_btn.sizeToFit();
        let sz = settings_btn.frame().size;
        settings_btn.setFrame(CGRect::new(CGPoint::new(right_edge - sz.width, row_top + 6.0), sz));
        settings_btn.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        settings_btn.setHidden(true);
        below_view.addSubview(&settings_btn);
        login_settings_button_ctrl = Some(settings_btn);
        y += 36.0;
    }
    let card3_bottom = y;
    below_view.add_item(DocItem::Card { top: card3_top, height: card3_bottom - card3_top });
    y += 24.0;

    // ===== Section 4: 状态 =====
    let header4 = section_title("状态");
    add_label_below(&header4, label_x, y, 300.0, 18.0);
    y += 18.0 + 14.0;
    let card4_top = y;
    let mut status_labels: Vec<Retained<NSTextField>> = Vec::new();
    let legend_ctrl: Retained<NSTextField>;
    {
        let state = ctx.state.borrow();
        let mut row_top = y;
        let mut count = 0usize;
        for platform in Platform::ALL {
            if !state.config.is_platform_enabled(platform) {
                continue;
            }
            let text = platform_status_text(&state, platform);
            let l = label(&text, system_font(13.0), secondary_label_color());
            l.setFrame(CGRect::new(CGPoint::new(label_x, row_top + 9.0), CGSize::new(right_edge - label_x, 18.0)));
            l.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
            below_view.addSubview(&l);
            below_view.add_item(DocItem::Sep { y: row_top + 36.0 });
            status_labels.push(l);
            row_top += 36.0;
            count += 1;
        }
        if count == 0 {
            let l = label("没有启用的平台，菜单栏将显示占位符", system_font(13.0), secondary_label_color());
            l.setFrame(CGRect::new(CGPoint::new(label_x, row_top + 9.0), CGSize::new(right_edge - label_x, 18.0)));
            below_view.addSubview(&l);
            row_top += 36.0;
        }
        drop(state);
        let legend_text = build_legend(&draft);
        let legend_font = system_font(11.0);
        let legend_h = measure_text_height(&legend_text, &legend_font, right_edge - label_x);
        let legend = label(&legend_text, legend_font, secondary_label_color());
        legend.setFrame(CGRect::new(
            CGPoint::new(label_x, row_top + 8.0),
            CGSize::new(right_edge - label_x, legend_h + 4.0),
        ));
        legend.setMaximumNumberOfLines(0);
        legend.setUsesSingleLineMode(false);
        legend.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        legend.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        below_view.addSubview(&legend);
        legend_ctrl = legend;
        y = row_top + 8.0 + legend_h + 8.0;
    }
    let card4_bottom = y;
    below_view.add_item(DocItem::Card { top: card4_top, height: card4_bottom - card4_top });

    // 下方容器高度
    let below_height = card4_bottom + 24.0;
    below_view.setFrame(CGRect::new(
        CGPoint::new(0.0, below_base_top),
        CGSize::new(window_w, below_height),
    ));
    // 文档高度
    let doc_height = below_base_top + below_height + 8.0;
    doc_view.setFrame(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(window_w, doc_height)));

    // 保存控件引用
    {
        let mut controls = controller.ivars().controls.borrow_mut();
        controls.zhipu_enabled = zhipu_enabled_ctrl;
        controls.zhipu_url = zhipu_url_ctrl;
        controls.zhipu_key = zhipu_key_ctrl;
        controls.zhipu_key_secure = zhipu_key_secure_ctrl;
        controls.zhipu_key_eye = zhipu_key_eye_ctrl;
        controls.deepseek_enabled = deepseek_enabled_ctrl;
        controls.deepseek_url = deepseek_url_ctrl;
        controls.deepseek_key = deepseek_key_ctrl;
        controls.deepseek_key_secure = deepseek_key_secure_ctrl;
        controls.deepseek_key_eye = deepseek_key_eye_ctrl;
        controls.deepseek_threshold = deepseek_threshold_ctrl;
        controls.deepseek_threshold_label = deepseek_threshold_label_ctrl;
        controls.opencode_enabled = opencode_enabled_ctrl;
        controls.opencode_url = opencode_url_ctrl;
        controls.opencode_key = opencode_key_ctrl;
        controls.opencode_key_secure = opencode_key_secure_ctrl;
        controls.opencode_key_eye = opencode_key_eye_ctrl;
        controls.timeout_stepper = timeout_stepper_ctrl;
        controls.timeout_label = timeout_label_ctrl;
        controls.interval_stepper = interval_stepper_ctrl;
        controls.interval_label = interval_label_ctrl;
        controls.rotation_stepper = rotation_stepper_ctrl;
        controls.rotation_label = rotation_label_ctrl;
        controls.display_mode_radio = display_mode_radios;
        controls.color_scheme_radio = color_scheme_radios;
        controls.usage_scheme_radio = usage_scheme_radios;
        controls.data_mode_radio = data_mode_radios;
        controls.login_item_switch = login_item_switch_ctrl;
        controls.login_item_status = login_item_status_ctrl;
        controls.login_settings_button = login_settings_button_ctrl;
        controls.status_labels = status_labels;
        controls.legend_label = Some(legend_ctrl);
        controls.quit_button = Some(quit_button);
        controls.discard_button = Some(discard_button);
        controls.refresh_button = Some(refresh_button);
        controls.save_button = Some(save_button);
        controls.zhipu_rows = zhipu_rows;
        controls.deepseek_rows = deepseek_rows;
        controls.opencode_rows = opencode_rows;
        controls.doc_view = Some(doc_view.clone());
        controls.below_view = Some(below_view.clone());
        controls.platform_card_index = platform_card_index;
        controls.platform_card_top = card1_top;
        controls.below_base_top = below_base_top;
        controls.below_height = below_height;
    }
    // 应用初始平台可见性（Zhipu 选中）
    controller.apply_platform_switch();
    controller.refresh_login_item_status();
    controller.load_controls_from_draft();

    *ctx.config_controller.borrow_mut() = Some(Retained::from(controller.clone()));

    // 关闭窗口时释放视图树/控制器，防止关闭后仍常驻
    let close_delegate = ConfigWindowCloseDelegate::new(mtm, Rc::downgrade(&ctx));
    unsafe { window.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*close_delegate))) };
    *ctx.config_close_delegate.borrow_mut() = Some(Retained::from(close_delegate));

    window
}

/// 重新载入草稿到配置窗口中已存在的控件（窗口再次打开时使用）
pub fn reload_config_window(ctx: &Rc<UiContext>) {
    let controller_obj = ctx.config_controller.borrow().clone();
    let Some(controller_obj) = controller_obj else { return };
    let Some(controller) = controller_obj.downcast_ref::<ConfigController>() else { return };
    let config = ctx.state.borrow().config.clone();
    *controller.ivars().draft.borrow_mut() = config;
    controller.load_controls_from_draft();
    controller.refresh_status_labels();
    controller.refresh_login_item_status();
}
