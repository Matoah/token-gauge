use std::sync::OnceLock;
use std::time::Duration;

use crate::config::{DeepSeekConfig, OpenCodeGoConfig, ZhipuConfig};
use crate::models::{
    BalanceResponse, BalanceSummary, OpenCodeGoSummary, OpenCodeGoUsageResponse, UsageResponse,
    UsageSummary,
};

#[derive(Debug, Clone)]
pub enum UsageError {
    InvalidURL,
    BadResponse,
    HttpStatus(i64),
    ApiError(String),
    Network(String),
}

impl UsageError {
    pub fn message(&self) -> String {
        match self {
            UsageError::InvalidURL => "请求地址无效".to_string(),
            UsageError::BadResponse => "服务端返回了无法解析的数据".to_string(),
            UsageError::HttpStatus(code) => format!("服务端返回 HTTP {code}"),
            UsageError::ApiError(msg) => format!("接口返回失败：{msg}"),
            UsageError::Network(msg) => msg.clone(),
        }
    }
}

pub struct UsageService;

impl UsageService {
    /// 智谱AI 用量：请求头 Authorization: <API Key>
    pub fn fetch_usage(
        config: &ZhipuConfig,
        timeout_seconds: i64,
    ) -> Result<UsageSummary, UsageError> {
        let mut request = validated_request(&config.base_url, timeout_seconds)?;
        let key = config.api_key.trim();
        if !key.is_empty() {
            request = request.header("Authorization", key);
        }
        let body = perform(request)?;
        let decoded: UsageResponse =
            serde_json::from_slice(&body).map_err(|_| UsageError::BadResponse)?;
        if !decoded.success || decoded.code != 200 {
            return Err(UsageError::ApiError(
                decoded.msg.unwrap_or_else(|| "未知错误".to_string()),
            ));
        }
        Ok(UsageSummary::from_limits(
            decoded
                .data
                .as_ref()
                .and_then(|d| d.limits.as_deref())
                .unwrap_or(&[]),
        ))
    }

    /// DeepSeek 余额：请求头 Authorization: Bearer <API Key>
    pub fn fetch_balance(
        config: &DeepSeekConfig,
        timeout_seconds: i64,
    ) -> Result<BalanceSummary, UsageError> {
        let mut request = validated_request(&config.base_url, timeout_seconds)?;
        request = request.header("Accept", "application/json");
        let key = config.api_key.trim();
        if !key.is_empty() {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let body = perform(request)?;
        let decoded: BalanceResponse =
            serde_json::from_slice(&body).map_err(|_| UsageError::BadResponse)?;
        BalanceSummary::from_response(&decoded).ok_or(UsageError::BadResponse)
    }

    /// OpenCode Go 用量：请求头 Authorization: Bearer <API Key>
    pub fn fetch_opencode_go(
        config: &OpenCodeGoConfig,
        timeout_seconds: i64,
    ) -> Result<OpenCodeGoSummary, UsageError> {
        let mut request = validated_request(&config.base_url, timeout_seconds)?;
        request = request.header("Accept", "application/json");
        let key = config.api_key.trim();
        if !key.is_empty() {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let body = match perform(request) {
            Ok(body) => body,
            Err(UsageError::HttpStatus(401)) => {
                return Err(UsageError::ApiError(
                    "API Key 无效，或该账号未开通 OpenCode Go 套餐".to_string(),
                ))
            }
            Err(UsageError::HttpStatus(403)) => {
                return Err(UsageError::ApiError(
                    "该 API Key 没有 OpenCode Go 套餐权限".to_string(),
                ))
            }
            Err(err) => return Err(err),
        };
        let decoded: OpenCodeGoUsageResponse =
            serde_json::from_slice(&body).map_err(|_| UsageError::BadResponse)?;
        OpenCodeGoSummary::from_response(&decoded).ok_or_else(|| {
            UsageError::ApiError("响应中没有用量数据，请确认账号已开通 OpenCode Go 套餐".to_string())
        })
    }
}

/// 复用一个全局 blocking Client：每次 build 都会启动独立的 tokio 运行时线程，
/// 反复创建/销毁既浪费内存也增加线程抖动；超时改由单请求 timeout 控制
fn shared_client() -> Result<&'static reqwest::blocking::Client, UsageError> {
    static CLIENT: OnceLock<Result<reqwest::blocking::Client, String>> = OnceLock::new();
    match CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .build()
            .map_err(|e| e.to_string())
    }) {
        Ok(client) => Ok(client),
        Err(err) => Err(UsageError::Network(err.clone())),
    }
}

/// 校验地址并构造 GET 请求
fn validated_request(
    url_string: &str,
    timeout_seconds: i64,
) -> Result<reqwest::blocking::RequestBuilder, UsageError> {
    let trimmed = url_string.trim();
    let url = reqwest::Url::parse(trimmed).map_err(|_| UsageError::InvalidURL)?;
    if url.scheme().is_empty() || url.host_str().is_none() {
        return Err(UsageError::InvalidURL);
    }
    let timeout = Duration::from_secs_f64((timeout_seconds.max(1)) as f64);
    Ok(shared_client()?.get(url).timeout(timeout))
}

fn perform(request: reqwest::blocking::RequestBuilder) -> Result<Vec<u8>, UsageError> {
    let response = request.send().map_err(map_reqwest_error)?;
    let status = response.status();
    if !status.is_success() {
        return Err(UsageError::HttpStatus(status.as_u16() as i64));
    }
    response
        .bytes()
        .map(|b| b.to_vec())
        .map_err(|e| UsageError::Network(e.to_string()))
}

fn map_reqwest_error(error: reqwest::Error) -> UsageError {
    if error.is_builder() {
        return UsageError::InvalidURL;
    }
    if error.is_timeout() {
        return UsageError::Network("请求超时".to_string());
    }
    UsageError::Network(error.to_string())
}
