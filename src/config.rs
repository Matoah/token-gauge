use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSNumber, NSString, NSUserDefaults};

/// 颜色显示方案
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorDisplayScheme {
    /// 按用量显示：按已使用百分比配色
    Usage,
    /// 按进度显示：按当前消耗速率推算的周期结束用量配色
    Progress,
}

impl ColorDisplayScheme {
    pub const ALL: [Self; 2] = [Self::Usage, Self::Progress];

    pub fn raw_value(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::Progress => "progress",
        }
    }

    pub fn from_raw(value: &str) -> Option<Self> {
        match value {
            "usage" => Some(Self::Usage),
            "progress" => Some(Self::Progress),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Usage => "按用量显示",
            Self::Progress => "按进度显示",
        }
    }
}

/// 菜单栏显示模式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBarDisplayMode {
    /// 普通模式：图标 + 彩点 + 数值
    Normal,
    /// 简约模式：仅图标，颜色跟该平台彩点颜色逻辑一致
    Minimal,
}

impl StatusBarDisplayMode {
    pub const ALL: [Self; 2] = [Self::Normal, Self::Minimal];

    pub fn raw_value(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Minimal => "minimal",
        }
    }

    pub fn from_raw(value: &str) -> Option<Self> {
        match value {
            "normal" => Some(Self::Normal),
            "minimal" => Some(Self::Minimal),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Normal => "普通模式：图标 + 彩点 + 数值",
            Self::Minimal => "简约模式：仅图标，颜色指示额度状态",
        }
    }
}

/// 用量显示方案：百分比数字展示已使用还是剩余
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageDisplayScheme {
    Used,
    Remaining,
}

impl UsageDisplayScheme {
    pub const ALL: [Self; 2] = [Self::Used, Self::Remaining];

    pub fn raw_value(self) -> &'static str {
        match self {
            Self::Used => "used",
            Self::Remaining => "remaining",
        }
    }

    pub fn from_raw(value: &str) -> Option<Self> {
        match value {
            "used" => Some(Self::Used),
            "remaining" => Some(Self::Remaining),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Used => "已使用百分比",
            Self::Remaining => "剩余百分比",
        }
    }
}

/// 用量详情面板的数据展示方式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataDisplayMode {
    /// 文本：传统分组列表展示数值与明细
    Text,
    /// 图表：以环形仪表盘展示各平台额度与余额构成
    Chart,
}

impl DataDisplayMode {
    pub const ALL: [Self; 2] = [Self::Text, Self::Chart];

    pub fn raw_value(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Chart => "chart",
        }
    }

    pub fn from_raw(value: &str) -> Option<Self> {
        match value {
            "text" => Some(Self::Text),
            "chart" => Some(Self::Chart),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Text => "文本",
            Self::Chart => "图表",
        }
    }
}

/// 支持的 AI 平台（菜单栏轮播与详情分组的顺序）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    /// 智谱AI：配额型，5 小时 / 周额度用量
    Zhipu,
    /// DeepSeek：余额型，仅账户余额
    DeepSeek,
    /// OpenCode Go：配额型，5 小时 / 周 / 月额度用量
    OpenCodeGo,
}

impl Platform {
    pub const ALL: [Self; 3] = [Self::Zhipu, Self::DeepSeek, Self::OpenCodeGo];

    pub fn raw_value(self) -> &'static str {
        match self {
            Self::Zhipu => "zhipu",
            Self::DeepSeek => "deepseek",
            Self::OpenCodeGo => "opencodeGo",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Zhipu => "智谱AI",
            Self::DeepSeek => "DeepSeek",
            Self::OpenCodeGo => "OpenCode Go",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Zhipu => 0,
            Self::DeepSeek => 1,
            Self::OpenCodeGo => 2,
        }
    }
}

/// 智谱AI 平台配置
#[derive(Debug, Clone, PartialEq)]
pub struct ZhipuConfig {
    pub enabled: bool,
    pub base_url: String,
    pub api_key: String,
}

impl Default for ZhipuConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            base_url: String::new(),
            api_key: String::new(),
        }
    }
}

/// DeepSeek 平台配置
#[derive(Debug, Clone, PartialEq)]
pub struct DeepSeekConfig {
    pub enabled: bool,
    pub base_url: String,
    pub api_key: String,
    /// 低余额阈值（账户币种，DeepSeek 为 CNY）：余额 ≤ 阈值红色、(阈值, 3×阈值] 蓝色、否则绿色；0 表示仅余额 ≤ 0 时红色
    pub low_balance_threshold: f64,
}

impl DeepSeekConfig {
    pub const DEFAULT_BASE_URL: &'static str = "https://api.deepseek.com/user/balance";

    pub fn default_config() -> Self {
        Self {
            enabled: false,
            base_url: Self::DEFAULT_BASE_URL.to_string(),
            api_key: String::new(),
            low_balance_threshold: 10.0,
        }
    }
}

/// OpenCode Go 平台配置
#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeGoConfig {
    pub enabled: bool,
    pub base_url: String,
    pub api_key: String,
}

impl OpenCodeGoConfig {
    pub const DEFAULT_BASE_URL: &'static str = "https://opencode.ai/zen/go/v1/usage";

    pub fn default_config() -> Self {
        Self {
            enabled: false,
            base_url: Self::DEFAULT_BASE_URL.to_string(),
            api_key: String::new(),
        }
    }
}

/// 用户配置，持久化到 UserDefaults
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub zhipu: ZhipuConfig,
    pub deepseek: DeepSeekConfig,
    pub opencode_go: OpenCodeGoConfig,
    pub timeout_seconds: i64,
    pub interval_minutes: i64,
    /// 菜单栏轮播间隔（秒）；0 表示不轮询，固定显示第一个启用平台
    pub rotation_seconds: i64,
    pub display_mode: StatusBarDisplayMode,
    pub color_display_scheme: ColorDisplayScheme,
    pub usage_display_scheme: UsageDisplayScheme,
    pub data_display_mode: DataDisplayMode,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            zhipu: ZhipuConfig::default(),
            deepseek: DeepSeekConfig::default_config(),
            opencode_go: OpenCodeGoConfig::default_config(),
            timeout_seconds: 10,
            interval_minutes: 5,
            rotation_seconds: 5,
            display_mode: StatusBarDisplayMode::Normal,
            color_display_scheme: ColorDisplayScheme::Usage,
            usage_display_scheme: UsageDisplayScheme::Used,
            data_display_mode: DataDisplayMode::Text,
        }
    }
}

const K_ZHIPU_ENABLED: &str = "config.zhipu.enabled";
const K_ZHIPU_BASE_URL: &str = "config.zhipu.baseURL";
const K_ZHIPU_API_KEY: &str = "config.zhipu.apiKey";
const K_DEEPSEEK_ENABLED: &str = "config.deepseek.enabled";
const K_DEEPSEEK_BASE_URL: &str = "config.deepseek.baseURL";
const K_DEEPSEEK_API_KEY: &str = "config.deepseek.apiKey";
const K_DEEPSEEK_LOW_BALANCE_THRESHOLD: &str = "config.deepseek.lowBalanceThreshold";
const K_OPENCODE_GO_ENABLED: &str = "config.opencodeGo.enabled";
const K_OPENCODE_GO_BASE_URL: &str = "config.opencodeGo.baseURL";
const K_OPENCODE_GO_API_KEY: &str = "config.opencodeGo.apiKey";
const K_TIMEOUT_SECONDS: &str = "config.timeoutSeconds";
const K_INTERVAL_MINUTES: &str = "config.intervalMinutes";
const K_ROTATION_SECONDS: &str = "config.rotationSeconds";
const K_DISPLAY_MODE: &str = "config.displayMode";
const K_COLOR_DISPLAY_SCHEME: &str = "config.colorDisplayScheme";
const K_USAGE_DISPLAY_SCHEME: &str = "config.usageDisplayScheme";
const K_DATA_DISPLAY_MODE: &str = "config.dataDisplayMode";

// 旧版单平台键：新键缺失时读取一次，迁入智谱平台
const K_LEGACY_BASE_URL: &str = "config.baseURL";
const K_LEGACY_API_KEY: &str = "config.apiKey";

impl Config {
    /// 已启用的平台（按 Platform::ALL 顺序）
    pub fn enabled_platforms(&self) -> Vec<Platform> {
        Platform::ALL
            .into_iter()
            .filter(|p| self.is_platform_enabled(*p))
            .collect()
    }

    pub fn is_platform_enabled(&self, platform: Platform) -> bool {
        match platform {
            Platform::Zhipu => self.zhipu.enabled,
            Platform::DeepSeek => self.deepseek.enabled,
            Platform::OpenCodeGo => self.opencode_go.enabled,
        }
    }

    pub fn load() -> Self {
        let defaults = unsafe { NSUserDefaults::standardUserDefaults() };
        Self::load_from(&defaults)
    }

    fn load_from(defaults: &NSUserDefaults) -> Self {
        let mut config = Config::default();

        let zhipu_enabled = defaults.objectForKey(&ns(K_ZHIPU_ENABLED));
        config.zhipu.enabled = zhipu_enabled
            .as_ref()
            .and_then(|o| o.downcast_ref::<NSNumber>())
            .map(|n| n.boolValue())
            .unwrap_or(true);
        if let Some(url) = string_value(defaults, K_ZHIPU_BASE_URL) {
            config.zhipu.base_url = url;
        } else if let Some(legacy) = string_value(defaults, K_LEGACY_BASE_URL) {
            config.zhipu.base_url = legacy;
        }
        if let Some(key) = string_value(defaults, K_ZHIPU_API_KEY) {
            config.zhipu.api_key = key;
        } else if let Some(legacy) = string_value(defaults, K_LEGACY_API_KEY) {
            config.zhipu.api_key = legacy;
        }

        config.deepseek.enabled = bool_value(defaults, K_DEEPSEEK_ENABLED).unwrap_or(false);
        config.deepseek.base_url = string_value(defaults, K_DEEPSEEK_BASE_URL)
            .unwrap_or_else(|| DeepSeekConfig::DEFAULT_BASE_URL.to_string());
        config.deepseek.api_key = string_value(defaults, K_DEEPSEEK_API_KEY).unwrap_or_default();
        config.deepseek.low_balance_threshold =
            double_value(defaults, K_DEEPSEEK_LOW_BALANCE_THRESHOLD).unwrap_or(10.0);

        config.opencode_go.enabled = bool_value(defaults, K_OPENCODE_GO_ENABLED).unwrap_or(false);
        config.opencode_go.base_url = string_value(defaults, K_OPENCODE_GO_BASE_URL)
            .unwrap_or_else(|| OpenCodeGoConfig::DEFAULT_BASE_URL.to_string());
        config.opencode_go.api_key =
            string_value(defaults, K_OPENCODE_GO_API_KEY).unwrap_or_default();

        config.timeout_seconds = int_value(defaults, K_TIMEOUT_SECONDS).unwrap_or(10);
        config.interval_minutes = int_value(defaults, K_INTERVAL_MINUTES).unwrap_or(5);
        config.rotation_seconds = int_value(defaults, K_ROTATION_SECONDS).unwrap_or(5);
        config.display_mode = string_value(defaults, K_DISPLAY_MODE)
            .and_then(|s| StatusBarDisplayMode::from_raw(&s))
            .unwrap_or(StatusBarDisplayMode::Normal);
        config.color_display_scheme = string_value(defaults, K_COLOR_DISPLAY_SCHEME)
            .and_then(|s| ColorDisplayScheme::from_raw(&s))
            .unwrap_or(ColorDisplayScheme::Usage);
        config.usage_display_scheme = string_value(defaults, K_USAGE_DISPLAY_SCHEME)
            .and_then(|s| UsageDisplayScheme::from_raw(&s))
            .unwrap_or(UsageDisplayScheme::Used);
        config.data_display_mode = string_value(defaults, K_DATA_DISPLAY_MODE)
            .and_then(|s| DataDisplayMode::from_raw(&s))
            .unwrap_or(DataDisplayMode::Text);
        config
    }

    pub fn store(&self) {
        let defaults = unsafe { NSUserDefaults::standardUserDefaults() };
        self.store_to(&defaults);
    }

    fn store_to(&self, defaults: &NSUserDefaults) {
        defaults.setBool_forKey(self.zhipu.enabled, &ns(K_ZHIPU_ENABLED));
        set_string(defaults, K_ZHIPU_BASE_URL, &self.zhipu.base_url);
        set_string(defaults, K_ZHIPU_API_KEY, &self.zhipu.api_key);
        defaults.setBool_forKey(self.deepseek.enabled, &ns(K_DEEPSEEK_ENABLED));
        set_string(defaults, K_DEEPSEEK_BASE_URL, &self.deepseek.base_url);
        set_string(defaults, K_DEEPSEEK_API_KEY, &self.deepseek.api_key);
        defaults.setDouble_forKey(self.deepseek.low_balance_threshold, &ns(K_DEEPSEEK_LOW_BALANCE_THRESHOLD));
        defaults.setBool_forKey(self.opencode_go.enabled, &ns(K_OPENCODE_GO_ENABLED));
        set_string(defaults, K_OPENCODE_GO_BASE_URL, &self.opencode_go.base_url);
        set_string(defaults, K_OPENCODE_GO_API_KEY, &self.opencode_go.api_key);
        defaults.setInteger_forKey(self.timeout_seconds as isize, &ns(K_TIMEOUT_SECONDS));
        defaults.setInteger_forKey(self.interval_minutes as isize, &ns(K_INTERVAL_MINUTES));
        defaults.setInteger_forKey(self.rotation_seconds as isize, &ns(K_ROTATION_SECONDS));
        set_string(defaults, K_DISPLAY_MODE, self.display_mode.raw_value());
        set_string(defaults, K_COLOR_DISPLAY_SCHEME, self.color_display_scheme.raw_value());
        set_string(defaults, K_USAGE_DISPLAY_SCHEME, self.usage_display_scheme.raw_value());
        set_string(defaults, K_DATA_DISPLAY_MODE, self.data_display_mode.raw_value());
    }
}

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

fn string_value(defaults: &NSUserDefaults, key: &str) -> Option<String> {
    let value = defaults.stringForKey(&ns(key))?;
    Some(value.to_string())
}

fn bool_value(defaults: &NSUserDefaults, key: &str) -> Option<bool> {
    let obj = defaults.objectForKey(&ns(key))?;
    obj.downcast_ref::<NSNumber>().map(|n| n.boolValue())
}

fn double_value(defaults: &NSUserDefaults, key: &str) -> Option<f64> {
    let obj = defaults.objectForKey(&ns(key))?;
    obj.downcast_ref::<NSNumber>().map(|n| n.doubleValue())
}

fn int_value(defaults: &NSUserDefaults, key: &str) -> Option<i64> {
    let obj = defaults.objectForKey(&ns(key))?;
    obj.downcast_ref::<NSNumber>().map(|n| n.integerValue() as i64)
}

fn set_string(defaults: &NSUserDefaults, key: &str, value: &str) {
    let string: Retained<NSString> = ns(value);
    let object: &AnyObject = &*string;
    unsafe {
        defaults.setObject_forKey(Some(object), &ns(key));
    }
}

