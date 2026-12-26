use std::cell::RefCell;
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSAppearance, NSColor, NSColorSpace, NSImage, NSImageRep, NSBitmapImageRep};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage,
    CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_foundation::{ns_string, NSObject, NSString, NSURL};

use crate::config::Platform;
use crate::models::SchemeColor;

/// 图标按平台缓存：避免菜单栏每次渲染/详情面板每次重绘都重新读盘解码
thread_local! {
    static ICON_CACHE: RefCell<HashMap<Platform, Option<Retained<NSImage>>>> =
        RefCell::new(HashMap::new());
    static TINTED_CACHE: RefCell<HashMap<(Platform, SchemeColor, bool), Retained<NSImage>>> =
        RefCell::new(HashMap::new());
}

/// 平台图标：内置官方图标的加载、简约模式用的单色剪影着色
pub struct PlatformIcon;

impl PlatformIcon {
    /// 生成图标的单色剪影（简约模式菜单栏着色用）：颜色为目标色，形状取原图字形、保留抗锯齿边缘
    ///
    /// 蒙版按图标结构自动选择：
    /// - 透明底图形 / 整体单色图形（如 DeepSeek 鲸鱼）：以 alpha 作蒙版；
    /// - 不透明底板 + 内嵌亮/暗字形（如智谱深灰底白 Z）：以不透明像素亮度中位数为底板亮度，
    ///   |亮度 − 底板| 按 95 分位归一化作蒙版，剥离底板只留字形（亮字 / 暗字两个方向均适用）
    pub fn tinted_silhouette(image: &NSImage, color: &NSColor) -> Retained<NSImage> {
        let Some(cg_image) = cg_image_from_nsimage(image) else {
            return Retained::from(image);
        };
        let width = CGImage::width(Some(&cg_image));
        let height = CGImage::height(Some(&cg_image));
        let pixel_count = width * height;
        if pixel_count == 0 {
            return Retained::from(image);
        }
        let color_space = CGColorSpace::new_device_rgb();
        let space = color_space.as_deref();
        let bitmap_info = bitmap_info();
        let mut src_buf: Vec<u8> = vec![0; width * height * 4];
        let Some(src_context) = (unsafe {
            CGBitmapContextCreate(
                src_buf.as_mut_ptr().cast(),
                width,
                height,
                8,
                width * 4,
                space,
                bitmap_info,
            )
        }) else {
            return Retained::from(image);
        };
        let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width as f64, height as f64));
        unsafe { CGContext::draw_image(Some(&src_context), rect, Some(&cg_image)) };
        let src = src_buf;

        fn luminance(src: &[u8], i: usize) -> f64 {
            let a = src[i + 3] as f64 / 255.0;
            if a <= 0.0 {
                return 0.0;
            }
            (0.299 * src[i] as f64 + 0.587 * src[i + 1] as f64 + 0.114 * src[i + 2] as f64)
                / 255.0
                / a
        }

        // 结构判定：主要不透明像素亮度离散度高、且透明占比低 → 不透明底板 + 内嵌字形
        let mut lums: Vec<f64> = Vec::new();
        let mut transparent = 0usize;
        let mut idx = 0usize;
        while idx < pixel_count * 4 {
            if src[idx + 3] >= 128 {
                lums.push(luminance(&src, idx));
            } else {
                transparent += 1;
            }
            idx += 4;
        }
        let mut plate_keying = false;
        let mut plate_lum = 0.0f64;
        let mut distance_scale = 1.0f64;
        if lums.len() > 10 {
            let mut sorted = lums.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
            let variance = sorted.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>()
                / sorted.len() as f64;
            let std = variance.sqrt();
            if std > 0.08 && (transparent as f64 / pixel_count as f64) < 0.25 {
                plate_keying = true;
                plate_lum = sorted[sorted.len() / 2];
                let mut distances: Vec<f64> =
                    sorted.iter().map(|v| (v - plate_lum).abs()).collect();
                distances.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let index = (0.95 * (distances.len() - 1) as f64) as usize;
                distance_scale = distances[index].max(0.02);
            }
        }

        // 底板边缘常带一圈与字形同亮度的描边/白边（如智谱图标的方形 rim）：
        // 多源 BFS 距离变换，把 alpha 边界数像素内的蒙版清零，剥离贴边描边、只留内部字形
        let mut boundary_dist: Vec<i32> = vec![-1; pixel_count];
        if plate_keying {
            let peel_pixels = (width.min(height) / 32).max(2) as i32;
            let is_opaque = |i: usize| src[i * 4 + 3] >= 128;
            let mut queue: Vec<usize> = Vec::with_capacity(pixel_count);
            for idx in 0..pixel_count {
                if !is_opaque(idx) {
                    continue;
                }
                let x = idx % width;
                let y = idx / width;
                let at_edge = x == 0 || y == 0 || x == width - 1 || y == height - 1;
                let touches_hole = (x > 0 && !is_opaque(idx - 1))
                    || (x < width - 1 && !is_opaque(idx + 1))
                    || (y > 0 && !is_opaque(idx - width))
                    || (y < height - 1 && !is_opaque(idx + width));
                if at_edge || touches_hole {
                    boundary_dist[idx] = 0;
                    queue.push(idx);
                }
            }
            let mut head = 0usize;
            while head < queue.len() {
                let i = queue[head];
                head += 1;
                if boundary_dist[i] >= peel_pixels {
                    continue;
                }
                let x = i % width;
                let y = i / width;
                let neighbors = [
                    if x > 0 { Some(i - 1) } else { None },
                    if x < width - 1 { Some(i + 1) } else { None },
                    if y > 0 { Some(i - width) } else { None },
                    if y < height - 1 { Some(i + width) } else { None },
                ];
                for n in neighbors.into_iter().flatten() {
                    if boundary_dist[n] == -1 && is_opaque(n) {
                        boundary_dist[n] = boundary_dist[i] + 1;
                        queue.push(n);
                    }
                }
            }
        }

        let tint = color.colorUsingColorSpace(unsafe { &NSColorSpace::deviceRGBColorSpace() });
        let (tr, tg, tb) = match tint {
            Some(t) => (
                t.redComponent() as f64,
                t.greenComponent() as f64,
                t.blueComponent() as f64,
            ),
            None => (0.5, 0.5, 0.5),
        };

        let mut dst_buf: Vec<u8> = vec![0; width * height * 4];
        let mut i = 0usize;
        while i < pixel_count * 4 {
            let alpha = src[i + 3] as f64 / 255.0;
            // boundary_dist == -1 表示距 alpha 边界超过剥离宽度（未被 BFS 触达）
            let mask = if plate_keying {
                if boundary_dist[i / 4] == -1 {
                    alpha * ((luminance(&src, i) - plate_lum).abs() / distance_scale).min(1.0)
                } else {
                    0.0
                }
            } else {
                alpha
            };
            dst_buf[i] = (tr * mask * 255.0) as u8;
            dst_buf[i + 1] = (tg * mask * 255.0) as u8;
            dst_buf[i + 2] = (tb * mask * 255.0) as u8;
            dst_buf[i + 3] = (mask * 255.0) as u8;
            i += 4;
        }

        let Some(silhouette_ctx) = (unsafe {
            CGBitmapContextCreate(
                dst_buf.as_mut_ptr().cast(),
                width,
                height,
                8,
                width * 4,
                space,
                bitmap_info,
            )
        }) else {
            return Retained::from(image);
        };
        let Some(silhouette) = CGBitmapContextCreateImage(Some(&silhouette_ctx)) else {
            return Retained::from(image);
        };
        let size = image.size();
        unsafe { NSImage::initWithCGImage_size(NSImage::alloc(), &silhouette, size) }
    }

    /// 内置官方图标（随包分发的 PNG，见 Assets/platform-icons 与 build-app.sh），按平台缓存
    pub fn default_icon(platform: Platform) -> Option<Retained<NSImage>> {
        ICON_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(cached) = cache.get(&platform) {
                return cached.clone();
            }
            let loaded = Self::load_default_icon(platform);
            cache.insert(platform, loaded.clone());
            loaded
        })
    }

    fn load_default_icon(platform: Platform) -> Option<Retained<NSImage>> {
        let name = resource_name(platform);
        for path in default_icon_paths(name) {
            let ns_path = NSString::from_str(&path);
            let url = NSURL::fileURLWithPath(&ns_path);
            let image = unsafe { NSImage::initWithContentsOfURL(NSImage::alloc(), &url) };
            if let Some(image) = image {
                return Some(image);
            }
        }
        None
    }

    /// 简约模式菜单栏用的着色剪影，按平台 + 配色 + 深浅色外观缓存：
    /// 剪影生成要做整图像素扫描（含 BFS 距离变换），不能每帧重算；
    /// 同一平台同一外观下只会显示一种配色，替换旧条目使缓存上限为 3 平台 × 2 外观
    pub fn tinted_icon(platform: Platform, color: SchemeColor) -> Option<Retained<NSImage>> {
        // 动态系统色按当前外观解析，深浅色需分别缓存；直接比较 NSString 避免每帧分配
        let dark = NSAppearance::currentDrawingAppearance()
            .name()
            .containsString(ns_string!("Dark"));
        if let Some(cached) = TINTED_CACHE
            .with(|cache| cache.borrow().get(&(platform, color, dark)).cloned())
        {
            return Some(cached);
        }
        let icon = Self::default_icon(platform)?;
        let ns_color = crate::drawing::ns_color_for_scheme(color);
        let tinted = Self::tinted_silhouette(&icon, &ns_color);
        TINTED_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            // 淘汰同平台同外观的旧配色，避免配色随用量/配置变化后旧剪影长期驻留
            cache.retain(|&(p, _, d), _| !(p == platform && d == dark));
            cache.insert((platform, color, dark), tinted.clone());
        });
        Some(tinted)
    }

    /// 清空着色剪影缓存（配置变更后调用，如切换回普通模式时释放剪影位图）
    pub fn clear_tinted_cache() {
        TINTED_CACHE.with(|cache| cache.borrow_mut().clear());
    }

    fn _unused(_: &NSObject) {}
}

fn resource_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Zhipu => "zhipu-icon",
        Platform::DeepSeek => "deepseek-icon",
        Platform::OpenCodeGo => "opencode-go-icon",
    }
}

/// 内置图标的候选位置：.app 的 Contents/Resources、可执行文件所在目录
fn default_icon_paths(name: &str) -> Vec<String> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(format!("{}/{}.png", dir.display(), name));
            if let Some(resources) = dir.parent().map(|p| p.join("Resources")) {
                paths.push(format!("{}/{}.png", resources.display(), name));
            }
        }
    }
    paths.push(format!("Assets/platform-icons/{name}.png"));
    paths
}

fn cg_image_from_nsimage(image: &NSImage) -> Option<Retained<CGImage>> {
    // 从 image 的首个 bitmap representation 取 CGImage；若无，则用 CGImageForProposedRect 兜底
    let reps = image.representations();
    for rep in reps.iter() {
        let rep: &NSImageRep = &rep;
        if let Some(bitmap) = rep.downcast_ref::<NSBitmapImageRep>() {
            if let Some(cg) = bitmap.CGImage() {
                return Some(cg);
            }
        }
    }
    // 通过绘制到临时 bitmap 获取 CGImage
    unsafe {
        let cg = image.CGImageForProposedRect_context_hints(
            std::ptr::null_mut(),
            None,
            None,
        )?;
        Some(cg)
    }
}

fn bitmap_info() -> u32 {
    let alpha = CGImageAlphaInfo::PremultipliedLast.0;
    let byte_order = CGImageByteOrderInfo::Order32Big.0;
    alpha | byte_order
}
