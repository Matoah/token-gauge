use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use crate::config::{Config, Platform};
use crate::models::{BalanceSummary, OpenCodeGoSummary, UsageSummary};
use crate::service::UsageService;

/// 后台查询结果（通过 mpsc 回到主线程）
#[derive(Debug)]
pub enum QueryResult {
    Zhipu(Result<UsageSummary, String>),
    DeepSeek(Result<BalanceSummary, String>),
    OpenCodeGo(Result<OpenCodeGoSummary, String>),
}

/// 应用状态：配置 + 分平台查询状态机 + 轮播定时器
pub struct AppState {
    pub config: Config,
    pub zhipu_usage: Option<UsageSummary>,
    pub deepseek_balance: Option<BalanceSummary>,
    pub opencode_go_usage: Option<OpenCodeGoSummary>,
    /// 各平台上次成功查询时间
    pub updates: [Option<DateTime<Utc>>; 3],
    /// 各平台最近一次错误；None 表示无错误（或尚未查询）
    pub errors: [Option<String>; 3],
    /// 菜单栏轮播当前帧序号（使用时对 enabled_platforms.count 取模）
    pub rotation_index: usize,

    /// 定时器（用 Instant 记录下次触发时间，在主循环 / NSTimer 中检查）
    pub next_query_at: Option<Instant>,
    pub next_rotation_at: Option<Instant>,

    /// 变更通知回调（由 AppDelegate 注入）
    on_change: Option<Box<dyn FnMut()>>,
    /// 后台查询结果到达时触发的 UI 刷新回调（不持有 AppState 借用，可在锁外调用）
    notify_ui: Rc<RefCell<Option<Box<dyn FnMut()>>>>,
    /// 后台查询结果队列
    result_tx: Sender<QueryResult>,
    result_rx: Receiver<QueryResult>,
}

impl AppState {
    pub fn new(config: Config) -> Rc<RefCell<Self>> {
        let (result_tx, result_rx) = mpsc::channel();
        Rc::new(RefCell::new(Self {
            config,
            zhipu_usage: None,
            deepseek_balance: None,
            opencode_go_usage: None,
            updates: [None, None, None],
            errors: [None, None, None],
            rotation_index: 0,
            next_query_at: None,
            next_rotation_at: None,
            on_change: None,
            notify_ui: Rc::new(RefCell::new(None)),
            result_tx,
            result_rx,
        }))
    }

    pub fn set_on_change(&mut self, callback: Box<dyn FnMut()>) {
        self.on_change = Some(callback);
    }

    /// 设置 UI 刷新回调（每次查询结果到达或轮播切帧后调用）
    pub fn set_ui_refresh(&self, callback: Box<dyn FnMut()>) {
        *self.notify_ui.borrow_mut() = Some(callback);
    }

    /// 请求一次 UI 刷新（外部定时器在 poll_results 后调用）
    pub fn request_ui_refresh(&self) {
        if let Some(cb) = self.notify_ui.borrow_mut().as_mut() {
            cb();
        }
    }

    fn notify(&mut self) {
        if let Some(cb) = self.on_change.as_mut() {
            cb();
        }
        if let Some(cb) = self.notify_ui.borrow_mut().as_mut() {
            cb();
        }
    }

    /// 启动：有启用的平台则立即查询一次，并按间隔安排自动查询与轮播
    pub fn start(&mut self) {
        if !self.config.enabled_platforms().is_empty() {
            self.refresh();
        }
        self.reschedule_query_timer();
        self.reschedule_rotation_timer();
    }

    /// 轮播当前显示的平台：不轮询时固定第一个启用平台；无启用平台返回 None（菜单栏显示占位符）
    pub fn current_platform(&self) -> Option<Platform> {
        let platforms = self.config.enabled_platforms();
        if platforms.is_empty() {
            return None;
        }
        if self.config.rotation_seconds <= 0 || platforms.len() <= 1 {
            return Some(platforms[0]);
        }
        Some(platforms[self.rotation_index % platforms.len()])
    }

    /// 保存新配置并立即生效（持久化 + 重排定时器 + 立即查询）
    pub fn apply(&mut self, new_config: Config) {
        self.config = new_config;
        self.config.store();
        crate::platform_icon::PlatformIcon::clear_tinted_cache();
        self.reschedule_query_timer();
        self.reschedule_rotation_timer();
        self.refresh();
        self.notify();
    }

    pub fn refresh(&mut self) {
        let cfg = self.config.clone();
        self.refresh_zhipu(&cfg);
        self.refresh_deepseek(&cfg);
        self.refresh_opencode_go(&cfg);
        self.notify();
    }

    fn refresh_zhipu(&mut self, cfg: &Config) {
        let idx = Platform::Zhipu.index();
        if !cfg.zhipu.enabled {
            self.errors[idx] = None;
            return;
        }
        if cfg.zhipu.base_url.trim().is_empty() {
            self.errors[idx] = Some("尚未配置请求地址".to_string());
            return;
        }
        let config = cfg.zhipu.clone();
        let timeout = cfg.timeout_seconds;
        let tx = self.result_tx.clone();
        thread::spawn(move || {
            let result = UsageService::fetch_usage(&config, timeout).map_err(|e| e.message());
            let _ = tx.send(QueryResult::Zhipu(result));
        });
    }

    fn refresh_deepseek(&mut self, cfg: &Config) {
        let idx = Platform::DeepSeek.index();
        if !cfg.deepseek.enabled {
            self.errors[idx] = None;
            return;
        }
        if cfg.deepseek.base_url.trim().is_empty() {
            self.errors[idx] = Some("尚未配置请求地址".to_string());
            return;
        }
        let config = cfg.deepseek.clone();
        let timeout = cfg.timeout_seconds;
        let tx = self.result_tx.clone();
        thread::spawn(move || {
            let result = UsageService::fetch_balance(&config, timeout).map_err(|e| e.message());
            let _ = tx.send(QueryResult::DeepSeek(result));
        });
    }

    fn refresh_opencode_go(&mut self, cfg: &Config) {
        let idx = Platform::OpenCodeGo.index();
        if !cfg.opencode_go.enabled {
            self.errors[idx] = None;
            return;
        }
        if cfg.opencode_go.base_url.trim().is_empty() {
            self.errors[idx] = Some("尚未配置请求地址".to_string());
            return;
        }
        let config = cfg.opencode_go.clone();
        let timeout = cfg.timeout_seconds;
        let tx = self.result_tx.clone();
        thread::spawn(move || {
            let result =
                UsageService::fetch_opencode_go(&config, timeout).map_err(|e| e.message());
            let _ = tx.send(QueryResult::OpenCodeGo(result));
        });
    }

    /// 处理后台查询结果；返回是否有状态变化
    pub fn poll_results(&mut self) -> bool {
        let mut changed = false;
        while let Ok(result) = self.result_rx.try_recv() {
            changed = true;
            match result {
                QueryResult::Zhipu(Ok(summary)) => {
                    self.zhipu_usage = Some(summary);
                    self.updates[Platform::Zhipu.index()] = Some(Utc::now());
                    self.errors[Platform::Zhipu.index()] = None;
                }
                QueryResult::Zhipu(Err(err)) => {
                    self.errors[Platform::Zhipu.index()] = Some(err);
                }
                QueryResult::DeepSeek(Ok(balance)) => {
                    self.deepseek_balance = Some(balance);
                    self.updates[Platform::DeepSeek.index()] = Some(Utc::now());
                    self.errors[Platform::DeepSeek.index()] = None;
                }
                QueryResult::DeepSeek(Err(err)) => {
                    self.errors[Platform::DeepSeek.index()] = Some(err);
                }
                QueryResult::OpenCodeGo(Ok(summary)) => {
                    self.opencode_go_usage = Some(summary);
                    self.updates[Platform::OpenCodeGo.index()] = Some(Utc::now());
                    self.errors[Platform::OpenCodeGo.index()] = None;
                }
                QueryResult::OpenCodeGo(Err(err)) => {
                    self.errors[Platform::OpenCodeGo.index()] = Some(err);
                }
            }
        }
        if changed {
            self.notify();
        }
        changed
    }

    /// 是否有待处理查询结果（供定时器判断是否需要刷新 UI）
    pub fn has_pending_results(&self) -> bool {
        false
    }

    pub fn reschedule_query_timer(&mut self) {
        let minutes = self.config.interval_minutes;
        if minutes > 0 {
            self.next_query_at = Some(Instant::now() + Duration::from_secs(minutes as u64 * 60));
        } else {
            self.next_query_at = None;
        }
    }

    /// 轮播定时器：仅在轮播开启且多平台启用时运转；切帧只是显示层行为，不触发网络请求
    pub fn reschedule_rotation_timer(&mut self) {
        let seconds = self.config.rotation_seconds;
        let count = self.config.enabled_platforms().len();
        if seconds > 0 && count > 1 {
            self.next_rotation_at = Some(Instant::now() + Duration::from_secs(seconds as u64));
        } else {
            self.next_rotation_at = None;
        }
    }

    /// 在主线程定时调用：到点则触发自动查询或轮播帧推进
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        let mut changed = false;

        if let Some(at) = self.next_query_at {
            if now >= at {
                self.reschedule_query_timer();
                self.refresh();
                changed = true;
            }
        }
        if let Some(at) = self.next_rotation_at {
            if now >= at {
                self.rotation_index = self.rotation_index.wrapping_add(1);
                self.reschedule_rotation_timer();
                self.notify();
                changed = true;
            }
        }
        changed
    }

    pub fn error_for(&self, platform: Platform) -> Option<&str> {
        self.errors[platform.index()].as_deref()
    }

    pub fn update_for(&self, platform: Platform) -> Option<DateTime<Utc>> {
        self.updates[platform.index()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Platform;

    #[test]
    fn rotation_returns_first_when_disabled() {
        let mut config = Config::default();
        config.zhipu.enabled = true;
        config.deepseek.enabled = true;
        config.rotation_seconds = 0;
        let state = AppState::new(config);
        let state = state.borrow();
        assert_eq!(state.current_platform(), Some(Platform::Zhipu));
    }

    #[test]
    fn rotation_cycles_platforms() {
        let mut config = Config::default();
        config.zhipu.enabled = true;
        config.deepseek.enabled = true;
        config.rotation_seconds = 5;
        let state = AppState::new(config);
        {
            let mut state = state.borrow_mut();
            state.rotation_index = 0;
            assert_eq!(state.current_platform(), Some(Platform::Zhipu));
            state.rotation_index = 1;
            assert_eq!(state.current_platform(), Some(Platform::DeepSeek));
            state.rotation_index = 2;
            assert_eq!(state.current_platform(), Some(Platform::Zhipu));
        }
    }

    #[test]
    fn no_platform_returns_none() {
        let mut config = Config::default();
        config.zhipu.enabled = false;
        config.deepseek.enabled = false;
        config.opencode_go.enabled = false;
        let state = AppState::new(config);
        assert_eq!(state.borrow().current_platform(), None);
    }
}
