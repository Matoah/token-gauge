use chrono::{DateTime, Local, TimeZone, Utc};
use serde::Deserialize;

use crate::config::{ColorDisplayScheme, UsageDisplayScheme};

// MARK: - 智谱AI 用量

#[derive(Debug, Clone, Deserialize)]
pub struct UsageResponse {
    #[serde(default)]
    pub code: i64,
    #[serde(default)]
    pub msg: Option<String>,
    #[serde(default)]
    pub data: Option<UsageData>,
    #[serde(default)]
    pub success: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UsageData {
    #[serde(default)]
    pub limits: Option<Vec<UsageLimit>>,
    #[serde(default)]
    pub level: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UsageLimit {
    #[serde(rename = "type", default)]
    pub limit_type: Option<String>,
    pub unit: i64, // 3 = 5 小时用量；6 = 周用量
    #[serde(default)]
    pub number: Option<i64>,
    #[serde(default)]
    pub usage: i64,
    #[serde(rename = "currentValue", default)]
    pub current_value: i64,
    #[serde(default)]
    pub remaining: Option<i64>,
    #[serde(default)]
    pub percentage: f64,
    #[serde(rename = "nextResetTime", default)]
    pub next_reset_time: Option<i64>,
}

/// 单个额度（5 小时 / 周）的用量详情
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaDetail {
    pub percent: i32,
    pub current_value: i64,
    pub usage: i64,
    pub next_reset_time: Option<DateTime<Utc>>,
}

impl QuotaDetail {
    /// 依用量显示方案返回展示用的百分比数字：已使用 / 剩余（超出额度时剩余为 0）
    pub fn display_percent(&self, scheme: UsageDisplayScheme) -> i32 {
        match scheme {
            UsageDisplayScheme::Used => self.percent,
            UsageDisplayScheme::Remaining => (100 - self.percent).max(0),
        }
    }

    /// 按进度显示方案的进度：以分钟粒度，按当前消耗速率推算整个周期结束时的用量百分比，可超过 100。
    /// 已使用时间（分钟）由「周期总长 − 距重置的剩余时间」倒推；总积分为 0、或已消耗但缺少重置时间时无法推算，返回 None。
    /// 未消耗（currentValue = 0）推算必为 0%，无需重置时间（智谱对未使用窗口不返回 nextResetTime）。
    /// 窗口初期速率样本过短，外推会把短时爆发消耗放大成超额，已进行时间不足窗口 10% 时按 10% 计
    pub fn projected_percent(&self, window_minutes: f64, now: DateTime<Utc>) -> Option<f64> {
        if self.usage <= 0 {
            return None;
        }
        if self.current_value <= 0 {
            return Some(0.0);
        }
        let reset = self.next_reset_time?;
        let window_seconds = window_minutes * 60.0;
        // 数据过期（已过重置时间）时按整个周期作为已使用时间
        let remaining = (reset - now).num_milliseconds() as f64 / 1000.0;
        let elapsed = (window_seconds - remaining).clamp(1.0, window_seconds);
        let sampled_elapsed = elapsed.max(window_seconds * 0.1);
        Some(self.current_value as f64 / sampled_elapsed * window_seconds * 100.0 / self.usage as f64)
    }
}

/// 从接口数据中提取的用量摘要
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageSummary {
    pub five_hour: Option<QuotaDetail>,
    pub weekly: Option<QuotaDetail>,
}

impl UsageSummary {
    /// 周期总长（分钟），用于按进度显示方案推算
    pub const FIVE_HOUR_WINDOW_MINUTES: f64 = 5.0 * 60.0;
    pub const WEEKLY_WINDOW_MINUTES: f64 = 7.0 * 24.0 * 60.0;

    pub fn from_limits(limits: &[UsageLimit]) -> Self {
        fn detail(limits: &[UsageLimit], unit: i64) -> Option<QuotaDetail> {
            let limit = limits.iter().find(|l| l.unit == unit)?;
            Some(QuotaDetail {
                percent: limit.percentage.round() as i32,
                current_value: limit.current_value,
                usage: limit.usage,
                next_reset_time: parse_epoch_date(limit.next_reset_time),
            })
        }
        Self {
            five_hour: detail(limits, 3),
            weekly: detail(limits, 6),
        }
    }
}

/// 接口时间戳可能为秒级或毫秒级，按量级归一为秒
fn parse_epoch_date(epoch: Option<i64>) -> Option<DateTime<Utc>> {
    let epoch = epoch?;
    if epoch <= 0 {
        return None;
    }
    let seconds = if epoch >= 100_000_000_000 {
        epoch as f64 / 1000.0
    } else {
        epoch as f64
    };
    Utc.timestamp_opt(seconds as i64, ((seconds - (seconds as i64) as f64) * 1e9).round() as u32)
        .single()
}

// MARK: - OpenCode Go 用量

/// OpenCode Go 用量接口响应（GET https://opencode.ai/zen/go/v1/usage）
#[derive(Debug, Clone, Deserialize)]
pub struct OpenCodeGoUsageResponse {
    #[serde(default)]
    pub usage: Option<OpenCodeGoUsageWindows>,
}

/// 三档额度窗口：rolling（5 小时）、weekly（周）、monthly（月）
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OpenCodeGoUsageWindows {
    #[serde(default)]
    pub rolling: Option<OpenCodeGoWindow>,
    #[serde(default)]
    pub weekly: Option<OpenCodeGoWindow>,
    #[serde(default)]
    pub monthly: Option<OpenCodeGoWindow>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OpenCodeGoWindow {
    #[serde(default)]
    pub status: Option<String>,
    /// 该窗口已使用百分比（0–100，可为小数）；接口缺该字段时为 None，不影响其余窗口解析
    #[serde(default)]
    pub percent: Option<f64>,
    /// 重置时间（ISO-8601，如 2026-08-13T04:26:00.580Z）
    #[serde(rename = "resetsAt", default, deserialize_with = "deserialize_resets_at")]
    pub resets_at: Option<String>,
}

fn deserialize_resets_at<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::String(s) => Ok(Some(s)),
        serde_json::Value::Number(n) => Ok(Some(n.to_string())),
        _ => Ok(None),
    }
}

/// 单档额度的用量详情
#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeGoWindowDetail {
    /// 已使用百分比（0–100，可超过 100）；接口未返回时为 None
    pub percent: Option<f64>,
    pub next_reset_time: Option<DateTime<Utc>>,
    pub status: Option<String>,
}

impl OpenCodeGoWindowDetail {
    /// 依用量显示方案返回展示用的百分比数字：已使用 / 剩余（超出额度时剩余为 0）；无数据返回 None
    pub fn display_percent(&self, scheme: UsageDisplayScheme) -> Option<i32> {
        let percent = self.percent?;
        match scheme {
            UsageDisplayScheme::Used => Some(percent.round() as i32),
            UsageDisplayScheme::Remaining => Some((100.0 - percent).max(0.0).round() as i32),
        }
    }

    /// 百分比展示文本（如「11%」），无数据为「--%」
    pub fn percent_text(&self, scheme: UsageDisplayScheme) -> String {
        self.display_percent(scheme)
            .map(|v| format!("{v}%"))
            .unwrap_or_else(|| "--%".to_string())
    }

    /// 按进度显示方案的进度：以分钟粒度，按当前消耗速率推算整个周期结束时的用量百分比，可超过 100。
    /// 已使用时间由「周期总长 − 距重置的剩余时间」倒推，窗口进行不足 10% 时按 10% 估算速率。
    pub fn projected_percent(&self, window_minutes: f64, now: DateTime<Utc>) -> Option<f64> {
        let percent = self.percent?;
        if percent <= 0.0 {
            return Some(0.0);
        }
        let reset = self.next_reset_time?;
        let window_seconds = window_minutes * 60.0;
        // 数据过期（已过重置时间）时按整个周期作为已使用时间
        let remaining = (reset - now).num_milliseconds() as f64 / 1000.0;
        let elapsed = (window_seconds - remaining).clamp(1.0, window_seconds);
        let sampled_elapsed = elapsed.max(window_seconds * 0.1);
        Some(percent / sampled_elapsed * window_seconds)
    }

    /// 状态文案：ok 显示「正常」，其余原样展示
    pub fn status_text(&self) -> String {
        match self.status.as_deref() {
            Some(status) if !status.is_empty() => {
                if status == "ok" {
                    "正常".to_string()
                } else {
                    status.to_string()
                }
            }
            _ => "--".to_string(),
        }
    }
}

/// 从接口数据中提取的 OpenCode Go 用量摘要
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpenCodeGoSummary {
    pub rolling: Option<OpenCodeGoWindowDetail>,
    pub weekly: Option<OpenCodeGoWindowDetail>,
    pub monthly: Option<OpenCodeGoWindowDetail>,
}

impl OpenCodeGoSummary {
    pub const ROLLING_WINDOW_MINUTES: f64 = 5.0 * 60.0;
    pub const WEEKLY_WINDOW_MINUTES: f64 = 7.0 * 24.0 * 60.0;
    pub const MONTHLY_WINDOW_MINUTES: f64 = 30.0 * 24.0 * 60.0;

    pub fn from_response(response: &OpenCodeGoUsageResponse) -> Option<Self> {
        let usage = response.usage.as_ref()?;
        let summary = Self {
            rolling: Self::detail(usage.rolling.as_ref()),
            weekly: Self::detail(usage.weekly.as_ref()),
            monthly: Self::detail(usage.monthly.as_ref()),
        };
        if summary.rolling.is_none() && summary.weekly.is_none() && summary.monthly.is_none() {
            return None;
        }
        Some(summary)
    }

    fn detail(window: Option<&OpenCodeGoWindow>) -> Option<OpenCodeGoWindowDetail> {
        let window = window?;
        // 连百分比都没有的窗口视为无数据，整体回落到「--%」占位
        let percent = window.percent?;
        Some(OpenCodeGoWindowDetail {
            percent: Some(percent),
            next_reset_time: Self::parse_date(window.resets_at.as_deref()),
            status: window.status.clone(),
        })
    }

    /// ISO-8601 时间串（可带小数秒）；也兼容秒级 / 毫秒级数字时间戳
    pub fn parse_date(text: Option<&str>) -> Option<DateTime<Utc>> {
        let raw = text?.trim();
        if raw.is_empty() {
            return None;
        }
        if let Ok(epoch) = raw.parse::<f64>() {
            let seconds = if epoch >= 100_000_000_000.0 {
                epoch / 1000.0
            } else {
                epoch
            };
            let secs = seconds.floor() as i64;
            let nanos = ((seconds - secs as f64) * 1e9).round() as u32;
            return Utc.timestamp_opt(secs, nanos.min(999_999_999)).single();
        }
        if let Ok(date) = DateTime::parse_from_rfc3339(raw) {
            return Some(date.with_timezone(&Utc));
        }
        // 无时区的 ISO 串兜底按 UTC 解析
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f") {
            return Some(Utc.from_utc_datetime(&naive));
        }
        None
    }
}

// MARK: - DeepSeek 余额

/// DeepSeek 余额接口响应
#[derive(Debug, Clone, Deserialize)]
pub struct BalanceResponse {
    #[serde(rename = "is_available", default)]
    pub is_available: bool,
    #[serde(rename = "balance_infos", default)]
    pub balance_infos: Vec<BalanceInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BalanceInfo {
    pub currency: String,
    #[serde(rename = "total_balance")]
    pub total_balance: String,
    #[serde(rename = "granted_balance")]
    pub granted_balance: String,
    #[serde(rename = "topped_up_balance")]
    pub topped_up_balance: String,
}

/// 余额三档配色区间（对应低余额阈值）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BalanceColorBand {
    /// 余额 ≤ 阈值
    Low,
    /// 阈值 < 余额 ≤ 3×阈值
    Nearing,
    /// 余额 > 3×阈值
    Plenty,
}

/// 从余额接口数据中提取的余额摘要（金额为账户币种，DeepSeek 为 CNY）
#[derive(Debug, Clone, PartialEq)]
pub struct BalanceSummary {
    pub currency: String,
    pub total: f64,
    pub granted: f64,
    pub topped_up: f64,
    pub is_available: bool,
}

impl BalanceSummary {
    pub fn from_response(response: &BalanceResponse) -> Option<Self> {
        // DeepSeek 实际只返回 CNY；防御性取 CNY 条目，否则取第一条
        let info = response
            .balance_infos
            .iter()
            .find(|i| i.currency == "CNY")
            .or_else(|| response.balance_infos.first())?;
        let total = amount(&info.total_balance)?;
        let granted = amount(&info.granted_balance)?;
        let topped_up = amount(&info.topped_up_balance)?;
        Some(Self {
            currency: info.currency.clone(),
            total,
            granted,
            topped_up,
            is_available: response.is_available,
        })
    }

    /// 币种符号；未知币种为空（数字前直接显示原币种代码的场景由详情页承担）
    pub fn currency_symbol(&self) -> &'static str {
        match self.currency.as_str() {
            "CNY" => "¥",
            "USD" => "$",
            _ => "",
        }
    }

    /// 菜单栏 / 详情标题行的显示文本，如「¥25.91」；非 CNY/USD 时前缀币种代码如「EUR 25.91」
    pub fn display_text(&self) -> String {
        let amount = amount_text(self.total);
        if self.currency_symbol().is_empty() {
            format!("{} {}", self.currency, amount)
        } else {
            format!("{}{}", self.currency_symbol(), amount)
        }
    }

    /// 依低余额阈值取配色区间
    pub fn color_band(&self, threshold: f64) -> BalanceColorBand {
        if self.total <= threshold {
            BalanceColorBand::Low
        } else if self.total <= threshold * 3.0 {
            BalanceColorBand::Nearing
        } else {
            BalanceColorBand::Plenty
        }
    }

    /// 金额文本：固定两位小数 + "," 千分位（不随系统语言变化）
    pub fn amount_text(value: f64) -> String {
        amount_text(value)
    }
}

/// 公开的金额格式化函数（供 UI 层复用）
pub fn format_amount(value: f64) -> String {
    amount_text(value)
}

fn amount_text(value: f64) -> String {
        let rounded = (value * 100.0).round() / 100.0;
        let negative = rounded < 0.0;
        let abs = rounded.abs();
        let integer = abs.trunc() as u64;
        let cents = ((abs - integer as f64) * 100.0).round() as u64;
        let integer_text: String = {
            let digits = integer.to_string();
            let mut out = String::new();
            for (i, ch) in digits.chars().enumerate() {
                if i > 0 && (digits.len() - i) % 3 == 0 {
                    out.push(',');
                }
                out.push(ch);
            }
            out
        };
        format!(
            "{}{}.{:02}",
            if negative { "-" } else { "" },
            integer_text,
            cents
        )
}

fn amount(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok()
}

// MARK: - 配色（与 Swift 版 schemeColor / usageColor / windowColor / balanceColor 对齐）

/// 配色类别（与 SwiftUI Color 语义对应）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SchemeColor {
    Green,
    Blue,
    Red,
    Gray,
}

/// 按方案的配色区间对百分比取色：按用量 [0,30] 绿、(30,70] 蓝、(70,∞) 红；
/// 按进度 [0,80] 绿、(80,100] 蓝、(100,∞) 红；无数据或负值灰色
pub fn scheme_color_for_percent(percent: Option<f64>, scheme: ColorDisplayScheme) -> SchemeColor {
    let Some(percent) = percent else {
        return SchemeColor::Gray;
    };
    if percent < 0.0 {
        return SchemeColor::Gray;
    }
    let (green_max, blue_max) = match scheme {
        ColorDisplayScheme::Usage => (30.0, 70.0),
        ColorDisplayScheme::Progress => (80.0, 100.0),
    };
    if percent <= green_max {
        SchemeColor::Green
    } else if percent <= blue_max {
        SchemeColor::Blue
    } else {
        SchemeColor::Red
    }
}

/// 依颜色显示方案取色（菜单栏圆点与用量详情百分比文字同色）：
/// 按用量看已使用百分比，按进度看推算的周期结束用量
pub fn usage_color(
    detail: Option<&QuotaDetail>,
    scheme: ColorDisplayScheme,
    window_minutes: f64,
    now: DateTime<Utc>,
) -> SchemeColor {
    match scheme {
        ColorDisplayScheme::Usage => {
            scheme_color_for_percent(detail.map(|d| d.percent as f64), scheme)
        }
        ColorDisplayScheme::Progress => scheme_color_for_percent(
            detail.and_then(|d| d.projected_percent(window_minutes, now)),
            scheme,
        ),
    }
}

/// OpenCode Go 单档额度取色（菜单栏圆点与详情数字同色）
pub fn window_color(
    window: Option<&OpenCodeGoWindowDetail>,
    scheme: ColorDisplayScheme,
    window_minutes: f64,
    now: DateTime<Utc>,
) -> SchemeColor {
    match scheme {
        ColorDisplayScheme::Usage => scheme_color_for_percent(window.and_then(|w| w.percent), scheme),
        ColorDisplayScheme::Progress => scheme_color_for_percent(
            window.and_then(|w| w.projected_percent(window_minutes, now)),
            scheme,
        ),
    }
}

/// DeepSeek 余额三档配色（菜单栏圆点与详情数字同色）：≤阈值 红、(阈值,3×阈值] 蓝、否则绿；无数据灰色
pub fn balance_color(balance: Option<&BalanceSummary>, threshold: f64) -> SchemeColor {
    let Some(balance) = balance else {
        return SchemeColor::Gray;
    };
    if balance.total < 0.0 {
        return SchemeColor::Gray;
    }
    match balance.color_band(threshold) {
        BalanceColorBand::Low => SchemeColor::Red,
        BalanceColorBand::Nearing => SchemeColor::Blue,
        BalanceColorBand::Plenty => SchemeColor::Green,
    }
}

/// 当前时间在配额窗口内已走过的比例 [0, 1]；无重置时间或窗口非法时返回 None
pub fn window_elapsed_fraction(
    next_reset_time: Option<DateTime<Utc>>,
    window_minutes: f64,
    now: DateTime<Utc>,
) -> Option<f64> {
    let reset = next_reset_time?;
    if window_minutes <= 0.0 {
        return None;
    }
    let window_seconds = window_minutes * 60.0;
    let remaining = (reset - now).num_milliseconds() as f64 / 1000.0;
    let elapsed = (window_seconds - remaining).clamp(0.0, window_seconds);
    Some(elapsed / window_seconds)
}

// MARK: - 格式化工具

pub fn format_thousands(value: i64) -> String {
    let negative = value < 0;
    let digits = value.abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if negative {
        format!("-{out}")
    } else {
        out
    }
}

/// 完整重置时间：yyyy-MM-dd HH:mm（本地时区）
pub fn reset_date_time(date: Option<DateTime<Utc>>) -> String {
    match date {
        Some(date) => date.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string(),
        None => "--".to_string(),
    }
}

/// 紧凑重置时间：MM-dd HH:mm（用于图表卡片内窄列展示）
pub fn short_reset_date_time(date: Option<DateTime<Utc>>) -> String {
    match date {
        Some(date) => date.with_timezone(&Local).format("%m-%d %H:%M").to_string(),
        None => "--".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amount_text_matches_foundation() {
        assert_eq!(BalanceSummary::amount_text(25.91), "25.91");
        assert_eq!(BalanceSummary::amount_text(1234.5), "1,234.50");
        assert_eq!(BalanceSummary::amount_text(0.0), "0.00");
        assert_eq!(BalanceSummary::amount_text(-12.3), "-12.30");
        assert_eq!(BalanceSummary::amount_text(1000000.0), "1,000,000.00");
    }

    #[test]
    fn thousands_matches() {
        assert_eq!(format_thousands(1234), "1,234");
        assert_eq!(format_thousands(0), "0");
        assert_eq!(format_thousands(-1234567), "-1,234,567");
    }

    #[test]
    fn parse_iso_dates() {
        let d = OpenCodeGoSummary::parse_date(Some("2026-08-12T17:10:09.580Z")).unwrap();
        assert_eq!(d.timestamp(), 1786554609);
        let e = OpenCodeGoSummary::parse_date(Some("1786554609")).unwrap();
        assert_eq!(e.timestamp(), 1786554609);
        let f = OpenCodeGoSummary::parse_date(Some("1786554609580")).unwrap();
        assert_eq!(f.timestamp(), 1786554609);
        assert!(OpenCodeGoSummary::parse_date(None).is_none());
        assert!(OpenCodeGoSummary::parse_date(Some("  ")).is_none());
    }

    #[test]
    fn scheme_colors() {
        assert_eq!(
            scheme_color_for_percent(Some(0.0), ColorDisplayScheme::Usage),
            SchemeColor::Green
        );
        assert_eq!(
            scheme_color_for_percent(Some(30.0), ColorDisplayScheme::Usage),
            SchemeColor::Green
        );
        assert_eq!(
            scheme_color_for_percent(Some(30.1), ColorDisplayScheme::Usage),
            SchemeColor::Blue
        );
        assert_eq!(
            scheme_color_for_percent(Some(70.0), ColorDisplayScheme::Usage),
            SchemeColor::Blue
        );
        assert_eq!(
            scheme_color_for_percent(Some(70.1), ColorDisplayScheme::Usage),
            SchemeColor::Red
        );
        assert_eq!(
            scheme_color_for_percent(Some(80.0), ColorDisplayScheme::Progress),
            SchemeColor::Green
        );
        assert_eq!(
            scheme_color_for_percent(Some(100.0), ColorDisplayScheme::Progress),
            SchemeColor::Blue
        );
        assert_eq!(
            scheme_color_for_percent(Some(100.1), ColorDisplayScheme::Progress),
            SchemeColor::Red
        );
        assert_eq!(
            scheme_color_for_percent(None, ColorDisplayScheme::Usage),
            SchemeColor::Gray
        );
    }

    #[test]
    fn projected_percent_clamps_early_window() {
        let now = Utc::now();
        let reset = now + chrono::Duration::minutes(300);
        let detail = QuotaDetail {
            percent: 10,
            current_value: 10,
            usage: 100,
            next_reset_time: Some(reset),
        };
        let projected = detail.projected_percent(300.0, now).unwrap();
        // 窗口刚开始：已进行时间按 10% 计 → 10 / 30 * 300 * 100 / 100 = 100%
        assert!((projected - 100.0).abs() < 0.01);
        let zero = QuotaDetail {
            percent: 0,
            current_value: 0,
            usage: 100,
            next_reset_time: None,
        };
        assert_eq!(zero.projected_percent(300.0, now), Some(0.0));
        let no_usage = QuotaDetail {
            percent: 0,
            current_value: 0,
            usage: 0,
            next_reset_time: None,
        };
        assert_eq!(no_usage.projected_percent(300.0, now), None);
    }

    #[test]
    fn balance_band_and_display() {
        let summary = BalanceSummary {
            currency: "CNY".to_string(),
            total: 25.91,
            granted: 0.0,
            topped_up: 25.91,
            is_available: true,
        };
        assert_eq!(summary.display_text(), "¥25.91");
        assert_eq!(summary.color_band(10.0), BalanceColorBand::Nearing);
        assert_eq!(summary.color_band(0.0), BalanceColorBand::Plenty);
    }
}
