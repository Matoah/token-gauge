
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::msg_send;

// 通过 Objective-C 运行时调用 ServiceManagement.framework 的 SMAppService。
// 应用为 ad-hoc 签名的 .app，打包进 Contents/MacOS；框架通过 link(name = "ServiceManagement") 链接。
#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}

fn app_service_class() -> Option<&'static AnyClass> {
    AnyClass::get(c"SMAppService")
}

/// SMAppService.mainApp
fn main_app_service() -> Option<Retained<AnyObject>> {
    let cls = app_service_class()?;
    unsafe {
        let obj: *mut AnyObject = msg_send![cls, mainAppService];
        if obj.is_null() {
            None
        } else {
            Retained::retain(obj)
        }
    }
}

/// 返回 (is_enabled, requires_approval, last_error)
pub fn status() -> (bool, bool, Option<String>) {
    let Some(service) = main_app_service() else {
        // SMAppService 不可用（macOS < 13 或框架未链接）
        return (false, false, None);
    };
    let raw_status: isize = unsafe { msg_send![&*service, status] };
    let (enabled, requires) = match raw_status {
        1 => (true, false), // SMAppServiceStatusEnabled
        2 => (false, true), // SMAppServiceStatusRequiresApproval
        _ => (false, false),
    };
    (enabled, requires, last_error())
}

pub fn set_enabled(enabled: bool) -> Option<String> {
    let Some(service) = main_app_service() else {
        return Some("当前系统不支持 SMAppService".to_string());
    };
    let mut error_ptr: *mut AnyObject = std::ptr::null_mut();
    let result: bool = unsafe {
        if enabled {
            msg_send![&*service, registerAndReturnError: &mut error_ptr]
        } else {
            msg_send![&*service, unregisterAndReturnError: &mut error_ptr]
        }
    };
    if result {
        set_last_error(None);
        None
    } else {
        let message = if error_ptr.is_null() {
            "未知错误".to_string()
        } else {
            unsafe {
                let description: *mut AnyObject = msg_send![error_ptr, localizedDescription];
                if description.is_null() {
                    "未知错误".to_string()
                } else {
                    let ns: Retained<objc2_foundation::NSString> =
                        Retained::retain(description.cast()).unwrap();
                    ns.to_string()
                }
            }
        };
        let full = format!("设置登录项失败：{message}");
        set_last_error(Some(full.clone()));
        Some(full)
    }
}

pub fn open_system_settings() {
    let Some(cls) = app_service_class() else {
        return;
    };
    unsafe {
        let _: () = msg_send![cls, openSystemSettingsLoginItems];
    }
}

thread_local! {
    static LAST_ERROR: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
}

fn set_last_error(error: Option<String>) {
    LAST_ERROR.with(|e| *e.borrow_mut() = error);
}

fn last_error() -> Option<String> {
    LAST_ERROR.with(|e| e.borrow().clone())
}
