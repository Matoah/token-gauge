use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSMenu, NSMenuDelegate,
    NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};

use objc2_foundation::{ns_string, NSNotification, NSObject, NSString, NSTimer};

use crate::config::Config;
use crate::config_view::{build_config_window, UiContext};
use crate::drawing::StatusFrameRenderer;
use crate::panel::{DetailsPanelState, DetailsPanelView};
use crate::state::AppState;

/// 应用当前状态：由 delegate 持有
pub struct AppIvars {
    pub state: Rc<RefCell<AppState>>,
    pub ctx: Rc<UiContext>,
    pub status_item: RefCell<Option<Retained<NSStatusItem>>>,
    pub panel_view: RefCell<Option<Retained<DetailsPanelView>>>,
    pub tick_timer: RefCell<Option<Retained<NSTimer>>>,
    /// 待刷新标记：后台线程置 true，主线程定时器消费
    pub dirty: Arc<AtomicBool>,
    /// 上次渲染时记录的系统外观名称对象（浅色/深色），直接比较 NSString 避免每 250ms 分配
    pub last_appearance: RefCell<Option<Retained<NSString>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppIvars]
    pub struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            self.setup_main_menu();
            self.setup_status_item();
            self.start_timer();
            let state = self.ivars().state.clone();
            state.borrow_mut().set_ui_refresh({
                let dirty = self.ivars().dirty.clone();
                Box::new(move || {
                    dirty.store(true, Ordering::SeqCst);
                })
            });
            state.borrow_mut().start();
            self.refresh_ui();
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window(&self, _sender: &NSApplication) -> bool {
            false
        }
    }

    unsafe impl NSMenuDelegate for AppDelegate {
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _menu: &NSMenu) {
            self.resize_panel();
        }
    }
);

impl AppDelegate {
    pub fn new() -> (Retained<Self>, Rc<RefCell<AppState>>) {
        let mtm = MainThreadMarker::new().expect("must be on main thread");
        let config = Config::load();
        let state = AppState::new(config);
        let ctx = UiContext::new(state.clone());
        let this = Self::alloc(mtm).set_ivars(AppIvars {
            state: state.clone(),
            ctx: ctx.clone(),
            status_item: RefCell::new(None),
            panel_view: RefCell::new(None),
            tick_timer: RefCell::new(None),
            dirty: Arc::new(AtomicBool::new(false)),
            last_appearance: RefCell::new(None),
        });
        let delegate: Retained<Self> = unsafe { msg_send![super(this), init] };

        // 打开配置窗口回调（Weak 捕获自身：避免 UiContext → 回调 → UiContext 的强引用环）
        {
            let ctx_open = std::rc::Rc::downgrade(&ctx);
            *ctx.open_config.borrow_mut() = Some(Box::new(move || {
                // 延迟到下一轮 runloop 打开配置窗口：避免在 NSMenu 事件跟踪循环中
                // 直接激活 App / 创建窗口引发重入（原 Swift 版用 DispatchQueue.main.async）
                let Some(ctx_for_block) = ctx_open.upgrade() else { return };
                let block = block2::RcBlock::new(move || {
                    let existing = ctx_for_block.config_window.borrow().clone();
                    if let Some(window) = existing {
                        crate::config_view::reload_config_window(&ctx_for_block);
                        let mtm = MainThreadMarker::new().unwrap();
                        let app = NSApplication::sharedApplication(mtm);
                        #[allow(deprecated)]
                        app.activateIgnoringOtherApps(true);
                        window.makeKeyAndOrderFront(None);
                    } else {
                        let window = build_config_window(ctx_for_block.clone());
                        *ctx_for_block.config_window.borrow_mut() = Some(window.clone());
                        let mtm = MainThreadMarker::new().unwrap();
                        let app = NSApplication::sharedApplication(mtm);
                        #[allow(deprecated)]
                        app.activateIgnoringOtherApps(true);
                        window.makeKeyAndOrderFront(None);
                    }
                });
                let run_loop = objc2_foundation::NSRunLoop::currentRunLoop();
                unsafe {
                    run_loop.performBlock(&block);
                }
            }));
        }
        // 退出应用回调
        {
            *ctx.quit.borrow_mut() = Some(Box::new(|| {
                let mtm = MainThreadMarker::new().unwrap();
                let app = NSApplication::sharedApplication(mtm);
                app.terminate(None);
            }));
        }
        (delegate, state)
    }

    /// 菜单栏应用没有主菜单时，Cmd+C/V/X 等快捷键无法经响应链分发到文本框，
    /// 需要挂一个标准的「编辑」菜单（目标为 nil，由第一响应者处理）
    fn setup_main_menu(&self) {
        let mtm = MainThreadMarker::new().expect("main thread");
        let main_menu = NSMenu::new(mtm);

        let app_item = NSMenuItem::new(mtm);
        let app_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("T·量"));
        let quit_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!("退出T·量"),
                Some(objc2::sel!(terminate:)),
                ns_string!("q"),
            )
        };
        app_menu.addItem(&quit_item);
        app_item.setSubmenu(Some(&app_menu));
        main_menu.addItem(&app_item);

        let edit_item = NSMenuItem::new(mtm);
        let edit_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("编辑"));
        let items: [(&str, &str, &str); 6] = [
            ("撤销", "undo:", "z"),
            ("重做", "redo:", "Z"),
            ("剪切", "cut:", "x"),
            ("拷贝", "copy:", "c"),
            ("粘贴", "paste:", "v"),
            ("全选", "selectAll:", "a"),
        ];
        for (title, action, key) in items {
            let c_action = std::ffi::CString::new(action).unwrap();
            let selector = objc2::runtime::Sel::register(&c_action);
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(selector),
                    &NSString::from_str(key),
                )
            };
            edit_menu.addItem(&item);
        }
        edit_item.setSubmenu(Some(&edit_menu));
        main_menu.addItem(&edit_item);

        let app = NSApplication::sharedApplication(mtm);
        app.setMainMenu(Some(&main_menu));
    }

    fn setup_status_item(&self) {
        let mtm = MainThreadMarker::new().expect("main thread");
        let bar = unsafe { NSStatusBar::systemStatusBar() };
        let item = bar.statusItemWithLength(unsafe { NSVariableStatusItemLength });

        let menu = NSMenu::new(mtm);
        let details_item = NSMenuItem::new(mtm);
        let panel_state = DetailsPanelState {
            selected_platform: None,
            hit_rects: Vec::new(),
            config_hover: false,
            on_open_config: None,
            size: objc2_core_foundation::CGSize::new(220.0, 80.0),
        };
        let panel_view = DetailsPanelView::new(mtm, self.ivars().state.clone(), panel_state);
        {
            // Weak 捕获菜单与上下文：面板视图由菜单项持有，强引用会形成
            // NSMenu → NSMenuItem → 面板视图 → 回调 → NSMenu 的引用环
            let ctx = std::rc::Rc::downgrade(&self.ivars().ctx);
            let menu_for_close = objc2::rc::Weak::from_retained(&menu);
            let mut panel = panel_view.panel_mut();
            panel.on_open_config = Some(Box::new(move || {
                if let Some(menu) = menu_for_close.load() {
                    // 先关闭当前菜单，避免 NSMenu 事件追踪循环干扰窗口焦点
                    menu.cancelTracking();
                }
                let Some(ctx) = ctx.upgrade() else { return };
                // 注意：take() 的 RefMut 只活在语句内，不能在持有借用时再 borrow_mut
                let cb = ctx.open_config.borrow_mut().take();
                if let Some(mut cb) = cb {
                    cb();
                    *ctx.open_config.borrow_mut() = Some(cb);
                }
            }));
        }
        let _size = panel_view.refresh();
        details_item.setView(Some(&panel_view));
        menu.addItem(&details_item);
        menu.setDelegate(Some(ProtocolObject::from_ref(self)));
        item.setMenu(Some(&menu));
        item.setVisible(true);
        *self.ivars().status_item.borrow_mut() = Some(item);
        *self.ivars().panel_view.borrow_mut() = Some(panel_view);

        self.render_status_item();
    }

    fn render_status_item(&self) {
        let mtm = MainThreadMarker::new().expect("main thread");
        let item = self.ivars().status_item.borrow().clone();
        let Some(item) = item else { return };
        let Some(button) = item.button(mtm) else { return };

        let state = self.ivars().state.borrow();
        let (max_w, max_h) = StatusFrameRenderer::max_frame_width(&state);
        let platform = state.current_platform();
        let size = objc2_core_foundation::CGSize::new(max_w.max(0.0), max_h.max(0.0));
        let image = StatusFrameRenderer::render(&state, platform, size);
        drop(state);
        if let Some(image) = image {
            button.setImage(Some(&image));
            // 内容宽度之外统一留左右各 4pt 边距（测量函数只返回内容宽度）
            item.setLength(max_w + 8.0);
        } else {
            item.setLength(24.0);
        }
    }

    fn resize_panel(&self) {
        let view = self.ivars().panel_view.borrow().clone();
        if let Some(view) = view {
            view.refresh();
        }
    }

    fn refresh_ui(&self) {
        self.render_status_item();
        self.resize_panel();
    }

    fn start_timer(&self) {
        let this: Retained<AppDelegate> = unsafe { Retained::retain(self as *const Self as *mut Self).unwrap() };
        let state = self.ivars().state.clone();
        let dirty = self.ivars().dirty.clone();
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(
                0.25,
                true,
                &block2::RcBlock::new(move |_timer| {
                    {
                        let mut s = state.borrow_mut();
                        s.tick();
                        s.poll_results();
                    }
                    let need_refresh = dirty.swap(false, Ordering::SeqCst);
                    if need_refresh {
                        this.render_status_item();
                        this.resize_panel();
                    }
                    // 外观（深浅色）变化检测：按 effectiveAppearance 名称比较
                    let mtm = MainThreadMarker::new().unwrap();
                    let app = NSApplication::sharedApplication(mtm);
                    let appearance = app.effectiveAppearance();
                    let name = appearance.name();
                    let changed = {
                        let last = this.ivars().last_appearance.borrow();
                        match last.as_ref() {
                            Some(prev) => !prev.isEqualToString(&name),
                            None => true,
                        }
                    };
                    if changed {
                        *this.ivars().last_appearance.borrow_mut() = Some(name);
                        this.render_status_item();
                    }
                }),
            )
        };
        *self.ivars().tick_timer.borrow_mut() = Some(timer);
    }
}

/// 主入口
pub fn run() {
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    let (delegate, state) = AppDelegate::new();
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // 保持 delegate 存活：通过 store 到 thread local
    KEEP_ALIVE.with(|slot| {
        *slot.borrow_mut() = Some(delegate);
    });
    KEEP_STATE.with(|slot| {
        *slot.borrow_mut() = Some(state);
    });
    app.run();
}

thread_local! {
    static KEEP_ALIVE: RefCell<Option<Retained<AppDelegate>>> = const { RefCell::new(None) };
    static KEEP_STATE: RefCell<Option<Rc<RefCell<AppState>>>> = const { RefCell::new(None) };
}
