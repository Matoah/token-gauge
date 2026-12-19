use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBezelStyle, NSButton, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSSegmentStyle,
    NSSegmentSwitchTracking, NSSegmentedControl, NSScrollView, NSStepper, NSSwitch, NSTextField,
    NSView, NSWindow,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{ns_string, NSArray, NSObject, NSString};

use crate::config::{
    ColorDisplayScheme, Config, DataDisplayMode, Platform, StatusBarDisplayMode, UsageDisplayScheme,
};
use crate::drawing::{
    label_color, red_color, secondary_label_color,
    system_font, system_font_weight,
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
        })
    }
}


define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    struct FlippedView;

    impl FlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl FlippedView {
    fn new(mtm: MainThreadMarker, frame: CGRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

/// 配置窗口表单字段（草稿）与控件引用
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
    pub zhipu_enabled: Option<Retained<NSButton>>,
    pub zhipu_url: Option<Retained<NSTextField>>,
    pub zhipu_key: Option<Retained<NSTextField>>,
    pub deepseek_enabled: Option<Retained<NSButton>>,
    pub deepseek_url: Option<Retained<NSTextField>>,
    pub deepseek_key: Option<Retained<NSTextField>>,
    pub deepseek_threshold: Option<Retained<NSStepper>>,
    pub deepseek_threshold_label: Option<Retained<NSTextField>>,
    pub opencode_enabled: Option<Retained<NSButton>>,
    pub opencode_url: Option<Retained<NSTextField>>,
    pub opencode_key: Option<Retained<NSTextField>>,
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
            self.update_platform_visibility();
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

        #[unsafe(method(openLoginSettings:))]
        fn open_login_settings(&self, _sender: &AnyObject) {
            crate::login_item::open_system_settings();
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

    /// 用草稿值刷新所有控件的显示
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
        if let Some(cb) = &controls.deepseek_enabled {
            cb.setState(if draft.deepseek.enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        }
        if let Some(tf) = &controls.deepseek_url {
            tf.setStringValue(&NSString::from_str(&draft.deepseek.base_url));
        }
        if let Some(tf) = &controls.deepseek_key {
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
        if let Some(tf) = &controls.zhipu_key {
            draft.zhipu.api_key = tf.stringValue().to_string();
        }
        if let Some(cb) = &controls.deepseek_enabled {
            draft.deepseek.enabled = cb.state() == NSControlStateValueOn;
        }
        if let Some(tf) = &controls.deepseek_url {
            draft.deepseek.base_url = tf.stringValue().to_string();
        }
        if let Some(tf) = &controls.deepseek_key {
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
        if let Some(tf) = &controls.opencode_key {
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

    fn update_platform_visibility(&self) {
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
            label.setStringValue(&NSString::from_str(&platform_status_text(&state, platform)));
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
                "登录项待系统允许，请前往系统设置开启".to_string()
            } else {
                String::new()
            };
            label.setStringValue(&NSString::from_str(&text));
            label.setHidden(text.is_empty());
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

/// 辅助：创建右对齐/指定字体的标签
fn label(text: &str, font: Retained<objc2_app_kit::NSFont>, color: Retained<NSColor>) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().expect("main thread");
    let field = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    field.setFont(Some(&font));
    field.setTextColor(Some(&color));
    field
}

/// 创建一个文本输入框
fn text_field(text: &str, placeholder: &str) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().expect("main thread");
    let field = NSTextField::textFieldWithString(&NSString::from_str(text), mtm);
    field.setPlaceholderString(Some(&NSString::from_str(placeholder)));
    field
}

/// 构造配置窗口（首次创建）
pub fn build_config_window(ctx: Rc<UiContext>) -> Retained<NSWindow> {
    let mtm = MainThreadMarker::new().expect("main thread");
    let controller = ConfigController::new(mtm, ctx.clone());

    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            CGRect::new(CGPoint::new(120.0, 120.0), CGSize::new(560.0, 640.0)),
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
    window.setContentSize(CGSize::new(560.0, 640.0));

    let content = window.contentView().expect("content view");
    content.setWantsLayer(true);
    content.setNeedsDisplay(true);

    // 底部操作栏
    let bottom_bar_h = 44.0;
    let content_frame = content.frame();
    let bottom_y = 0.0;
    let quit_button = unsafe {
        let b = NSButton::buttonWithTitle_target_action(
            ns_string!("退出T·量"),
            Some(&controller),
            Some(sel!(quitClicked:)),
            mtm,
        );
        b.setBezelStyle(NSBezelStyle::Push);
        // 红色文字
        let keys: [&objc2_foundation::NSAttributedStringKey; 2] = unsafe {
            [objc2_app_kit::NSFontAttributeName, objc2_app_kit::NSForegroundColorAttributeName]
        };
        let quit_font = system_font(13.0);
        let quit_color = red_color();
        let font: &AnyObject = quit_font.as_ref();
        let color: &AnyObject = quit_color.as_ref();
        let attrs_dict =
            objc2_foundation::NSDictionary::from_slices(&keys, &[font, color]);
        let attr = objc2_foundation::NSAttributedString::new_with_attributes(
            ns_string!("退出T·量"),
            &attrs_dict,
        );
        b.setAttributedTitle(&attr);
        b.setFrame(CGRect::new(CGPoint::new(16.0, bottom_y + 10.0), CGSize::new(96.0, 26.0)));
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
        b.setFrame(CGRect::new(CGPoint::new(330.0, bottom_y + 10.0), CGSize::new(88.0, 26.0)));
        b
    };
    content.addSubview(&discard_button);
    let refresh_button = unsafe {
        let b = NSButton::buttonWithTitle_target_action(
            ns_string!("立即刷新"),
            Some(&controller),
            Some(sel!(refreshClicked:)),
            mtm,
        );
        b.setFrame(CGRect::new(CGPoint::new(370.0, bottom_y + 10.0), CGSize::new(88.0, 26.0)));
        b
    };
    content.addSubview(&refresh_button);
    let save_button = unsafe {
        let b = NSButton::buttonWithTitle_target_action(
            ns_string!("保存并刷新"),
            Some(&controller),
            Some(sel!(saveClicked:)),
            mtm,
        );
        b.setBezelStyle(NSBezelStyle::Push);
        b.setFrame(CGRect::new(CGPoint::new(444.0, bottom_y + 10.0), CGSize::new(100.0, 26.0)));
        b.setKeyEquivalent(ns_string!("\r"));
        b
    };
    content.addSubview(&save_button);

    // 滚动区
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), CGRect::new(CGPoint::new(0.0, bottom_bar_h), CGSize::new(content_frame.size.width, content_frame.size.height - bottom_bar_h)));
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setDrawsBackground(false);
    scroll.setBorderType(objc2_app_kit::NSBorderType::NoBorder);
    scroll.setAutoresizingMask(
        objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
            | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
    );

    // 文档视图
    let doc_height = 900.0;
    let doc_view = FlippedView::new(
        mtm,
        CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(content_frame.size.width, doc_height)),
    );
    doc_view.setWantsLayer(true);
    scroll.setDocumentView(Some(&doc_view));
    content.addSubview(&scroll);

    // 布局变量：y 从上往下，转换成 AppKit 左下原点坐标（flipped 更直观，用自定义坐标换算）
    let content_w = content_frame.size.width;
    let mut y = 16.0;

    // 区块标题辅助
    let add_label = |view: &NSTextField, x: f64, top_y: f64, w: f64, h: f64| {
        view.setFrame(CGRect::new(CGPoint::new(x, top_y), CGSize::new(w, h)));
        doc_view.addSubview(view);
    };

    // 标题（平台配置）
    let section_title = |text: &str| {
        label(text, system_font_weight(13.0, unsafe { objc2_app_kit::NSFontWeightSemibold }), label_color())
    };

    // ===== 平台配置 =====
    let title_platform = section_title("平台配置");
    add_label(&title_platform, 20.0, y, 200.0, 20.0);
    y += 30.0;

    // 平台切换 segmented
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
    segments.setSelectedSegment(0);
    segments.setFrame(CGRect::new(CGPoint::new(20.0, y), CGSize::new(content_w - 40.0, 26.0)));
    doc_view.addSubview(&segments);
    y += 40.0;

    // 平台字段容器
    let mut zhipu_rows: Vec<Retained<NSView>> = Vec::new();
    let mut deepseek_rows: Vec<Retained<NSView>> = Vec::new();
    let mut opencode_rows: Vec<Retained<NSView>> = Vec::new();

    let mut zhipu_enabled_ctrl: Option<Retained<NSButton>> = None;
    let mut zhipu_url_ctrl: Option<Retained<NSTextField>> = None;
    let mut zhipu_key_ctrl: Option<Retained<NSTextField>> = None;
    let draft = ctx.state.borrow().config.clone();

    // 智谱字段
    {
        let enabled = unsafe {
            NSButton::checkboxWithTitle_target_action(
                ns_string!("启用此平台"),
                None,
                None,
                mtm,
            )
        };
        enabled.setState(if draft.zhipu.enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        enabled.setFrame(CGRect::new(CGPoint::new(20.0, y), CGSize::new(200.0, 22.0)));
        doc_view.addSubview(&enabled);
        zhipu_rows.push(enabled.clone().into_super().into_super());
        zhipu_enabled_ctrl = Some(enabled);
        y += 30.0;
        let url_label = label("请求地址", system_font(12.0), label_color());
        add_label(&url_label, 20.0, y, 90.0, 18.0);
        let url = text_field(&draft.zhipu.base_url, "https://example.com/api/limit");
        url.setFrame(CGRect::new(CGPoint::new(110.0, y), CGSize::new(content_w - 130.0, 24.0)));
        doc_view.addSubview(&url);
        zhipu_rows.push(url.clone().into_super().into_super());
        zhipu_url_ctrl = Some(url);
        y += 34.0;
        let key_label = label("API Key", system_font(12.0), label_color());
        add_label(&key_label, 20.0, y, 90.0, 18.0);
        let key = text_field(&draft.zhipu.api_key, "留空则不携带 Authorization 请求头");
        key.setFrame(CGRect::new(CGPoint::new(110.0, y), CGSize::new(content_w - 130.0, 24.0)));
        doc_view.addSubview(&key);
        zhipu_rows.push(key.clone().into_super().into_super());
        zhipu_key_ctrl = Some(key);
        y += 44.0;
    }

    // DeepSeek 字段
    let mut deepseek_enabled_ctrl: Option<Retained<NSButton>> = None;
    let mut deepseek_url_ctrl: Option<Retained<NSTextField>> = None;
    let mut deepseek_key_ctrl: Option<Retained<NSTextField>> = None;
    let mut deepseek_threshold_ctrl: Option<Retained<NSStepper>> = None;
    let mut deepseek_threshold_label_ctrl: Option<Retained<NSTextField>> = None;
    {
        let enabled = unsafe {
            NSButton::checkboxWithTitle_target_action(
                ns_string!("启用此平台"),
                None,
                None,
                mtm,
            )
        };
        enabled.setState(if draft.deepseek.enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        enabled.setFrame(CGRect::new(CGPoint::new(20.0, y), CGSize::new(200.0, 22.0)));
        doc_view.addSubview(&enabled);
        deepseek_rows.push(enabled.clone().into_super().into_super());
        deepseek_enabled_ctrl = Some(enabled);
        y += 30.0;
        let url_label = label("请求地址", system_font(12.0), label_color());
        add_label(&url_label, 20.0, y, 90.0, 18.0);
        let url = text_field(&draft.deepseek.base_url, crate::config::DeepSeekConfig::DEFAULT_BASE_URL);
        url.setFrame(CGRect::new(CGPoint::new(110.0, y), CGSize::new(content_w - 130.0, 24.0)));
        doc_view.addSubview(&url);
        deepseek_rows.push(url.clone().into_super().into_super());
        deepseek_url_ctrl = Some(url);
        y += 34.0;
        let key_label = label("API Key", system_font(12.0), label_color());
        add_label(&key_label, 20.0, y, 90.0, 18.0);
        let key = text_field(&draft.deepseek.api_key, "留空则不携带 Authorization 请求头");
        key.setFrame(CGRect::new(CGPoint::new(110.0, y), CGSize::new(content_w - 130.0, 24.0)));
        doc_view.addSubview(&key);
        deepseek_rows.push(key.clone().into_super().into_super());
        deepseek_key_ctrl = Some(key);
        y += 34.0;
        let th_label = label(&format!("低余额阈值：{}", format_threshold(draft.deepseek.low_balance_threshold)), system_font(12.0), label_color());
        th_label.setFrame(CGRect::new(CGPoint::new(20.0, y), CGSize::new(200.0, 20.0)));
        doc_view.addSubview(&th_label);
        let stepper = NSStepper::initWithFrame(NSStepper::alloc(mtm), CGRect::new(CGPoint::new(170.0, y), CGSize::new(20.0, 26.0)));
        stepper.setMinValue(0.0);
        stepper.setMaxValue(10000.0);
        stepper.setIncrement(1.0);
        stepper.setDoubleValue(draft.deepseek.low_balance_threshold);
        unsafe {
            stepper.setTarget(Some(&controller));
            stepper.setAction(Some(sel!(thresholdChanged:)));
        }
        doc_view.addSubview(&stepper);
        deepseek_threshold_ctrl = Some(stepper);
        deepseek_threshold_label_ctrl = Some(th_label);
        y += 40.0;
    }

    // OpenCode Go 字段
    let mut opencode_enabled_ctrl: Option<Retained<NSButton>> = None;
    let mut opencode_url_ctrl: Option<Retained<NSTextField>> = None;
    let mut opencode_key_ctrl: Option<Retained<NSTextField>> = None;
    {
        let enabled = unsafe {
            NSButton::checkboxWithTitle_target_action(
                ns_string!("启用此平台"),
                None,
                None,
                mtm,
            )
        };
        enabled.setState(if draft.opencode_go.enabled { NSControlStateValueOn } else { NSControlStateValueOff });
        enabled.setFrame(CGRect::new(CGPoint::new(20.0, y), CGSize::new(200.0, 22.0)));
        doc_view.addSubview(&enabled);
        opencode_rows.push(enabled.clone().into_super().into_super());
        opencode_enabled_ctrl = Some(enabled);
        y += 30.0;
        let url_label = label("请求地址", system_font(12.0), label_color());
        add_label(&url_label, 20.0, y, 90.0, 18.0);
        let url = text_field(&draft.opencode_go.base_url, crate::config::OpenCodeGoConfig::DEFAULT_BASE_URL);
        url.setFrame(CGRect::new(CGPoint::new(110.0, y), CGSize::new(content_w - 130.0, 24.0)));
        doc_view.addSubview(&url);
        opencode_rows.push(url.clone().into_super().into_super());
        opencode_url_ctrl = Some(url);
        y += 34.0;
        let key_label = label("API Key", system_font(12.0), label_color());
        add_label(&key_label, 20.0, y, 90.0, 18.0);
        let key = text_field(&draft.opencode_go.api_key, "留空则不携带 Authorization 请求头");
        key.setFrame(CGRect::new(CGPoint::new(110.0, y), CGSize::new(content_w - 130.0, 24.0)));
        doc_view.addSubview(&key);
        opencode_rows.push(key.clone().into_super().into_super());
        opencode_key_ctrl = Some(key);
        y += 44.0;
    }

    // ===== 查询（全局） =====
    let title_query = section_title("查询（全局）");
    add_label(&title_query, 20.0, y, 200.0, 20.0);
    y += 32.0;
    let mut timeout_stepper_ctrl: Option<Retained<NSStepper>> = None;
    let mut timeout_label_ctrl: Option<Retained<NSTextField>> = None;
    let mut interval_stepper_ctrl: Option<Retained<NSStepper>> = None;
    let mut interval_label_ctrl: Option<Retained<NSTextField>> = None;
    let mut rotation_stepper_ctrl: Option<Retained<NSStepper>> = None;
    let mut rotation_label_ctrl: Option<Retained<NSTextField>> = None;
    {
        // 超时
        let timeout_label = label(&format!("超时时间：{} 秒", draft.timeout_seconds), system_font(12.0), label_color());
        add_label(&timeout_label, 20.0, y, 220.0, 20.0);
        timeout_label_ctrl = Some(timeout_label);
        let stepper = NSStepper::initWithFrame(NSStepper::alloc(mtm), CGRect::new(CGPoint::new(260.0, y), CGSize::new(20.0, 26.0)));
        stepper.setMinValue(1.0);
        stepper.setMaxValue(600.0);
        stepper.setIncrement(1.0);
        stepper.setIntegerValue(draft.timeout_seconds as isize);
        unsafe {
            stepper.setTarget(Some(&controller));
            stepper.setAction(Some(sel!(timeoutChanged:)));
        }
        doc_view.addSubview(&stepper);
        timeout_stepper_ctrl = Some(stepper);
        y += 34.0;
        // 查询间隔
        let suffix = if draft.interval_minutes == 0 { "（不自动查询）" } else { "" };
        let interval_label = label(&format!("自动查询间隔：{} 分钟{}", draft.interval_minutes, suffix), system_font(12.0), label_color());
        add_label(&interval_label, 20.0, y, 300.0, 20.0);
        interval_label_ctrl = Some(interval_label);
        let stepper = NSStepper::initWithFrame(NSStepper::alloc(mtm), CGRect::new(CGPoint::new(260.0, y), CGSize::new(20.0, 26.0)));
        stepper.setMinValue(0.0);
        stepper.setMaxValue(1440.0);
        stepper.setIncrement(1.0);
        stepper.setIntegerValue(draft.interval_minutes as isize);
        unsafe {
            stepper.setTarget(Some(&controller));
            stepper.setAction(Some(sel!(intervalChanged:)));
        }
        doc_view.addSubview(&stepper);
        interval_stepper_ctrl = Some(stepper);
        y += 34.0;
        // 轮播间隔
        let suffix = if draft.rotation_seconds == 0 { "（不轮询，固定显示第一个启用平台）" } else { "" };
        let rotation_label = label(&format!("轮询间隔：{} 秒{}", draft.rotation_seconds, suffix), system_font(12.0), label_color());
        add_label(&rotation_label, 20.0, y, 400.0, 20.0);
        rotation_label_ctrl = Some(rotation_label);
        let stepper = NSStepper::initWithFrame(NSStepper::alloc(mtm), CGRect::new(CGPoint::new(260.0, y), CGSize::new(20.0, 26.0)));
        stepper.setMinValue(0.0);
        stepper.setMaxValue(60.0);
        stepper.setIncrement(1.0);
        stepper.setIntegerValue(draft.rotation_seconds as isize);
        unsafe {
            stepper.setTarget(Some(&controller));
            stepper.setAction(Some(sel!(rotationChanged:)));
        }
        doc_view.addSubview(&stepper);
        rotation_stepper_ctrl = Some(stepper);
        y += 44.0;
    }

    // ===== 通用 =====
    let title_general = section_title("通用");
    add_label(&title_general, 20.0, y, 200.0, 20.0);
    y += 32.0;

    // 显示模式单选
    let mut display_mode_radios: Vec<Retained<NSButton>> = Vec::new();
    let add_radio = |title: &str, tag: isize, action: objc2::runtime::Sel, y_ref: &mut f64, doc: &NSView, ctrl: &Retained<ConfigController>| -> Retained<NSButton> {
        let b = unsafe {
            NSButton::radioButtonWithTitle_target_action(
                &NSString::from_str(title),
                Some(ctrl),
                Some(action),
                mtm,
            )
        };
        b.setTag(tag);
        b.setFrame(CGRect::new(CGPoint::new(24.0, *y_ref), CGSize::new(content_w - 48.0, 22.0)));
        doc.addSubview(&b);
        *y_ref += 26.0;
        b
    };
    let dm_label = label("显示模式", system_font(12.0), secondary_label_color());
    add_label(&dm_label, 20.0, y, 100.0, 18.0);
    y += 22.0;
    for (i, mode) in StatusBarDisplayMode::ALL.iter().enumerate() {
        display_mode_radios.push(add_radio(mode.display_name(), i as isize, sel!(displayModeChanged:), &mut y, &doc_view, &controller));
    }
    y += 6.0;
    let cs_label = label("颜色显示方案", system_font(12.0), secondary_label_color());
    add_label(&cs_label, 20.0, y, 120.0, 18.0);
    y += 22.0;
    let mut color_scheme_radios: Vec<Retained<NSButton>> = Vec::new();
    for (i, scheme) in ColorDisplayScheme::ALL.iter().enumerate() {
        color_scheme_radios.push(add_radio(scheme.display_name(), i as isize, sel!(colorSchemeChanged:), &mut y, &doc_view, &controller));
    }
    y += 6.0;
    let us_label = label("用量显示方案", system_font(12.0), secondary_label_color());
    add_label(&us_label, 20.0, y, 120.0, 18.0);
    y += 22.0;
    let mut usage_scheme_radios: Vec<Retained<NSButton>> = Vec::new();
    for (i, scheme) in UsageDisplayScheme::ALL.iter().enumerate() {
        usage_scheme_radios.push(add_radio(scheme.display_name(), i as isize, sel!(usageSchemeChanged:), &mut y, &doc_view, &controller));
    }
    y += 6.0;
    let data_label = label("数据展示方式", system_font(12.0), secondary_label_color());
    add_label(&data_label, 20.0, y, 120.0, 18.0);
    y += 22.0;
    let mut data_mode_radios: Vec<Retained<NSButton>> = Vec::new();
    for (i, mode) in DataDisplayMode::ALL.iter().enumerate() {
        data_mode_radios.push(add_radio(mode.display_name(), i as isize, sel!(dataModeChanged:), &mut y, &doc_view, &controller));
    }
    y += 6.0;

    // 登录时打开
    let login_label = label("登录时打开", system_font(12.0), label_color());
    add_label(&login_label, 20.0, y, 160.0, 20.0);
    let login_switch = NSSwitch::initWithFrame(NSSwitch::alloc(mtm), CGRect::new(CGPoint::new(140.0, y), CGSize::new(40.0, 24.0)));
    let (enabled, _, _) = crate::login_item::status();
    login_switch.setState(if enabled { NSControlStateValueOn } else { NSControlStateValueOff });
    unsafe {
        login_switch.setTarget(Some(&controller));
        login_switch.setAction(Some(sel!(loginItemToggled:)));
    }
    doc_view.addSubview(&login_switch);
    let login_status = label("", system_font(11.0), objc2_app_kit::NSColor::systemOrangeColor());
    login_status.setFrame(CGRect::new(CGPoint::new(190.0, y), CGSize::new(content_w - 210.0, 22.0)));
    doc_view.addSubview(&login_status);
    y += 36.0;

    // ===== 状态 =====
    let title_status = section_title("状态");
    add_label(&title_status, 20.0, y, 200.0, 20.0);
    y += 28.0;
    let mut status_labels: Vec<Retained<NSTextField>> = Vec::new();
    for platform in Platform::ALL {
        if !draft.is_platform_enabled(platform) {
            continue;
        }
        let text = {
            let state = ctx.state.borrow();
            platform_status_text(&state, platform)
        };
        let l = label(&text, system_font(12.0), secondary_label_color());
        l.setFrame(CGRect::new(CGPoint::new(20.0, y), CGSize::new(content_w - 40.0, 18.0)));
        l.setSelectable(true);
        doc_view.addSubview(&l);
        status_labels.push(l);
        y += 22.0;
    }
    let legend = label(&build_legend(&draft), system_font(11.0), secondary_label_color());
    legend.setMaximumNumberOfLines(0);
    legend.setFrame(CGRect::new(CGPoint::new(20.0, y), CGSize::new(content_w - 40.0, 100.0)));
    doc_view.addSubview(&legend);
    y += 110.0;

    // 保存控件引用
    {
        let mut controls = controller.ivars().controls.borrow_mut();
        controls.platform_segments = Some(segments);
        controls.zhipu_enabled = zhipu_enabled_ctrl;
        controls.zhipu_url = zhipu_url_ctrl;
        controls.zhipu_key = zhipu_key_ctrl;
        controls.deepseek_enabled = deepseek_enabled_ctrl;
        controls.deepseek_url = deepseek_url_ctrl;
        controls.deepseek_key = deepseek_key_ctrl;
        controls.deepseek_threshold = deepseek_threshold_ctrl;
        controls.deepseek_threshold_label = deepseek_threshold_label_ctrl;
        controls.opencode_enabled = opencode_enabled_ctrl;
        controls.opencode_url = opencode_url_ctrl;
        controls.opencode_key = opencode_key_ctrl;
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
        controls.login_item_switch = Some(login_switch);
        controls.login_item_status = Some(login_status);
        controls.status_labels = status_labels;
        controls.legend_label = Some(legend);
        controls.quit_button = Some(quit_button);
        controls.discard_button = Some(discard_button);
        controls.refresh_button = Some(refresh_button);
        controls.save_button = Some(save_button);
        controls.zhipu_rows = zhipu_rows;
        controls.deepseek_rows = deepseek_rows;
        controls.opencode_rows = opencode_rows;
    }
    controller.update_platform_visibility();
    controller.refresh_login_item_status();
    let final_height = (y + 20.0).max(doc_height);
    doc_view.setFrame(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(content_frame.size.width, final_height)));

    // 控制器需在窗口生命周期内保持存活：存入 UiContext
    *ctx.config_controller.borrow_mut() = Some(Retained::from(controller.clone()));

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
