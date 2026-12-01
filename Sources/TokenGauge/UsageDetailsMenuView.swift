import SwiftUI

/// 详情面板共享数值与时间格式化工具（文本与图表两种展示方式复用）
enum UsageFormatters {
    static func thousands(_ value: Int) -> String {
        thousandsFormatter.string(from: NSNumber(value: value)) ?? "\(value)"
    }

    /// 完整重置时间：yyyy-MM-dd HH:mm
    static func resetDateTime(_ date: Date?) -> String {
        guard let date else { return "--" }
        return resetFormatter.string(from: date)
    }

    /// 紧凑重置时间：MM-dd HH:mm（用于图表卡片内窄列展示）
    static func shortResetDateTime(_ date: Date?) -> String {
        guard let date else { return "--" }
        return shortResetFormatter.string(from: date)
    }

    private static let thousandsFormatter: NumberFormatter = {
        let formatter = NumberFormatter()
        formatter.numberStyle = .decimal
        formatter.usesGroupingSeparator = true
        // 固定使用 "," 千分位，不随系统语言变化
        formatter.locale = Locale(identifier: "en_US_POSIX")
        return formatter
    }()

    private static let resetFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "yyyy-MM-dd HH:mm"
        return formatter
    }()

    private static let shortResetFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "MM-dd HH:mm"
        return formatter
    }()
}

/// 状态栏菜单中的「用量详情」面板：顶部为平台页签（多平台）/ 平台标题（单平台）与右上角打开配置图标，
/// 支持文本列表与图表（环形仪表盘）两种数据展示方式
struct UsageDetailsMenuView: View {
    @ObservedObject var state: AppState
    /// 点击右上角图标打开 T·量 配置窗口
    var onOpenConfig: () -> Void = {}
    /// 用户点选的页签；未点选或所选平台已停用时回落到第一个启用平台（菜单视图常驻，选择在会话内保留）
    @State private var selectedPlatform: Platform?

    private var platforms: [Platform] { state.config.enabledPlatforms }

    /// 当前生效页签：platforms 非空时必有值
    private var selection: Platform? {
        if let selectedPlatform, platforms.contains(selectedPlatform) { return selectedPlatform }
        return platforms.first
    }

    /// 固定面板宽度：图表模式不低于 288pt 以容纳并排多环；3 个及以上平台启用时加宽以容纳页签与右上角图标
    private var panelWidth: CGFloat {
        let baseWidth: CGFloat = {
            if state.config.dataDisplayMode == .chart {
                return 288
            }
            return platforms.count > 1 ? 280 : 220
        }()
        return platforms.count >= 3 ? max(baseWidth, 316) : baseWidth
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            headerBar
            if platforms.isEmpty {
                Text("没有启用的平台")
                    .font(.system(size: 12))
                    .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    .padding(.bottom, 2)
            } else {
                platformContent
            }
        }
        .padding(.horizontal, 14)
        .padding(.top, 6)
        .padding(.bottom, 10)
        // 固定宽度：数据刷新时菜单宽度不跳动；高度结构恒定（无数据时显示占位符）
        .frame(width: panelWidth, alignment: .leading)
    }

    /// 顶部栏：多平台为可切换页签，单平台为当前平台标识，无平台为应用名；右侧固定「打开T·量」图标按钮
    private var headerBar: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .center, spacing: 8) {
                if platforms.count > 1 {
                    ForEach(platforms) { platform in
                        TabItem(platform: platform, isSelected: platform == selection) {
                            selectedPlatform = platform
                        }
                    }
                } else if let platform = platforms.first {
                    PlatformHeaderTitle(platform: platform)
                } else {
                    Text("T·量")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(Color(nsColor: .labelColor))
                        .padding(.vertical, 3)
                }
                Spacer(minLength: 8)
                OpenConfigButton(action: onOpenConfig)
            }
            .padding(.bottom, 6)
            Divider()
        }
    }

    /// 内容区：各启用平台常驻布局、仅选中页可见，ZStack 取最高页高度，切页签时菜单高度不跳动
    private var platformContent: some View {
        let isChart = state.config.dataDisplayMode == .chart
        return ZStack(alignment: .top) {
            if state.config.zhipu.enabled {
                Group {
                    if isChart {
                        ZhipuChartContent(
                            usage: state.zhipuUsage,
                            scheme: state.config.colorDisplayScheme,
                            usageScheme: state.config.usageDisplayScheme
                        )
                    } else {
                        zhipuContent
                    }
                }
                .opacity(selection == .zhipu ? 1 : 0)
            }
            if state.config.deepseek.enabled {
                Group {
                    if isChart {
                        DeepSeekChartContent(
                            balance: state.deepSeekBalance,
                            threshold: state.config.deepseek.lowBalanceThreshold
                        )
                    } else {
                        BalanceBlock(
                            balance: state.deepSeekBalance,
                            threshold: state.config.deepseek.lowBalanceThreshold
                        )
                    }
                }
                .opacity(selection == .deepseek ? 1 : 0)
            }
            if state.config.opencodeGo.enabled {
                Group {
                    if isChart {
                        OpenCodeGoChartContent(
                            usage: state.openCodeGoUsage,
                            scheme: state.config.colorDisplayScheme,
                            usageScheme: state.config.usageDisplayScheme
                        )
                    } else {
                        openCodeGoContent
                    }
                }
                .opacity(selection == .opencodeGo ? 1 : 0)
            }
        }
    }

    /// OpenCode Go 页：5 小时、周、月三个额度块
    private var openCodeGoContent: some View {
        VStack(alignment: .leading, spacing: 6) {
            OpenCodeGoWindowBlock(
                title: "5小时额度",
                window: state.openCodeGoUsage?.rolling,
                scheme: state.config.colorDisplayScheme,
                usageScheme: state.config.usageDisplayScheme,
                windowMinutes: OpenCodeGoSummary.rollingWindowMinutes
            )
            Divider()
            OpenCodeGoWindowBlock(
                title: "周额度",
                window: state.openCodeGoUsage?.weekly,
                scheme: state.config.colorDisplayScheme,
                usageScheme: state.config.usageDisplayScheme,
                windowMinutes: OpenCodeGoSummary.weeklyWindowMinutes
            )
            Divider()
            OpenCodeGoWindowBlock(
                title: "月额度",
                window: state.openCodeGoUsage?.monthly,
                scheme: state.config.colorDisplayScheme,
                usageScheme: state.config.usageDisplayScheme,
                windowMinutes: OpenCodeGoSummary.monthlyWindowMinutes
            )
        }
    }

    /// 智谱页：5 小时与周两个额度块
    private var zhipuContent: some View {
        VStack(alignment: .leading, spacing: 6) {
            QuotaBlock(
                title: "5小时额度",
                detail: state.zhipuUsage?.fiveHour,
                scheme: state.config.colorDisplayScheme,
                usageScheme: state.config.usageDisplayScheme,
                windowMinutes: UsageSummary.fiveHourWindowMinutes
            )
            Divider()
            QuotaBlock(
                title: "周额度",
                detail: state.zhipuUsage?.weekly,
                scheme: state.config.colorDisplayScheme,
                usageScheme: state.config.usageDisplayScheme,
                windowMinutes: UsageSummary.weeklyWindowMinutes
            )
        }
    }
}

/// 下划线式页签项：平台图标 + 名称，选中项加粗并带系统色下划线
private struct TabItem: View {
    let platform: Platform
    let isSelected: Bool
    let action: () -> Void

    var body: some View {
        HStack(spacing: 4) {
            if let icon = PlatformIcon.defaultIcon(for: platform) {
                // 固定宽高：可缩放 Image 无固有宽度，页签并排时可能被压成 0 宽而不显示
                let height = platformIconHeight(platform)
                Image(nsImage: icon)
                    .resizable()
                    .scaledToFit()
                    .frame(width: height * icon.size.width / max(icon.size.height, 1), height: height)
            }
            Text(platform.displayName)
                .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
                .foregroundStyle(Color(nsColor: isSelected ? .labelColor : .secondaryLabelColor))
                .lineLimit(1)
                .fixedSize()
        }
        .padding(.vertical, 3)
        // 下划线以 overlay 绘制（与页签内容等宽、不参与布局），向下偏移紧贴顶部栏分割线上方
        .overlay(alignment: .bottom) {
            if isSelected {
                Capsule()
                    .fill(Color.accentColor)
                    .frame(height: 2)
                    .offset(y: 6)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture(perform: action)
    }
}

/// 单平台顶部栏标题：平台图标 + 名称，与多平台页签保持视觉一致
private struct PlatformHeaderTitle: View {
    let platform: Platform

    var body: some View {
        HStack(spacing: 4) {
            if let icon = PlatformIcon.defaultIcon(for: platform) {
                let height = platformIconHeight(platform)
                Image(nsImage: icon)
                    .resizable()
                    .scaledToFit()
                    .frame(width: height * icon.size.width / max(icon.size.height, 1), height: height)
            }
            Text(platform.displayName)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(Color(nsColor: .labelColor))
                .lineLimit(1)
                .fixedSize()
        }
        .padding(.vertical, 3)
    }
}

/// 顶部栏右上角「打开T·量」图标按钮
private struct OpenConfigButton: View {
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        Image(systemName: "gearshape")
            .font(.system(size: 13, weight: .medium))
            .foregroundStyle(Color(nsColor: isHovered ? .labelColor : .secondaryLabelColor))
            .frame(width: 22, height: 22)
            .background(
                RoundedRectangle(cornerRadius: 5)
                    .fill(Color.primary.opacity(isHovered ? 0.1 : 0))
            )
            .contentShape(RoundedRectangle(cornerRadius: 5))
            .onHover { isHovered = $0 }
            .onTapGesture(perform: action)
            .help("打开T·量")
            .accessibilityLabel("打开T·量")
            .accessibilityAddTraits(.isButton)
    }
}

private struct QuotaBlock: View {
    let title: String
    let detail: QuotaDetail?
    let scheme: ColorDisplayScheme
    let usageScheme: UsageDisplayScheme
    let windowMinutes: Double

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(title)
                    .font(.system(size: 13, weight: .semibold))
                Spacer(minLength: 8)
                Text(detail.map { "\($0.displayPercent(scheme: usageScheme))%" } ?? "--%")
                    .font(.system(size: 13, weight: .semibold, design: .rounded).monospacedDigit())
                    // 与菜单栏对应行圆点同色：配色始终基于实际用量（按进度方案取推算值），与所显数字方案无关
                    .foregroundStyle(usageColor(for: detail, scheme: scheme, windowMinutes: windowMinutes))
            }
            Grid(alignment: .leading, horizontalSpacing: 10, verticalSpacing: 2) {
                GridRow {
                    Text("积分")
                        .font(.system(size: 12))
                        .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    Text(pointsText)
                        .font(.system(size: 12).monospacedDigit())
                        .gridColumnAlignment(.trailing)
                }
                GridRow {
                    Text("重置")
                        .font(.system(size: 12))
                        .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    Text(resetText)
                        .font(.system(size: 12).monospacedDigit())
                        .gridColumnAlignment(.trailing)
                }
            }
        }
    }

    /// 积分使用详情：currentValue / usage，千分位格式化
    private var pointsText: String {
        guard let detail else { return "--" }
        return "\(UsageFormatters.thousands(detail.currentValue)) / \(UsageFormatters.thousands(detail.usage))"
    }

    /// 重置时间：yyyy-MM-dd HH:mm
    private var resetText: String {
        UsageFormatters.resetDateTime(detail?.nextResetTime)
    }
}

/// 页签图标高度：智谱与 OpenCode Go 为方块构图，DeepSeek 鲸鱼取小一档
private func platformIconHeight(_ platform: Platform) -> CGFloat {
    switch platform {
    case .zhipu: return 15
    case .opencodeGo: return 14
    case .deepseek: return 12
    }
}

/// OpenCode Go 单档额度块：标题行显示百分比（与菜单栏对应行圆点同色），下为状态与重置时间
private struct OpenCodeGoWindowBlock: View {
    let title: String
    let window: OpenCodeGoWindowDetail?
    let scheme: ColorDisplayScheme
    let usageScheme: UsageDisplayScheme
    let windowMinutes: Double

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(title)
                    .font(.system(size: 13, weight: .semibold))
                Spacer(minLength: 8)
                Text(window?.percentText(scheme: usageScheme) ?? "--%")
                    .font(.system(size: 13, weight: .semibold, design: .rounded).monospacedDigit())
                    // 与菜单栏对应行圆点同色：配色始终基于实际用量（按进度方案取推算值），与所显数字方案无关
                    .foregroundStyle(windowColor(for: window, scheme: scheme, windowMinutes: windowMinutes))
            }
            Grid(alignment: .leading, horizontalSpacing: 10, verticalSpacing: 2) {
                GridRow {
                    Text("状态")
                        .font(.system(size: 12))
                        .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    Text(window?.statusText ?? "--")
                        .font(.system(size: 12))
                        .foregroundStyle(window?.status == "ok" || window?.status == nil
                                         ? Color(nsColor: .labelColor) : Color.orange)
                        .gridColumnAlignment(.trailing)
                }
                GridRow {
                    Text("重置")
                        .font(.system(size: 12))
                        .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    Text(resetText)
                        .font(.system(size: 12).monospacedDigit())
                        .gridColumnAlignment(.trailing)
                }
            }
        }
    }

    /// 重置时间：yyyy-MM-dd HH:mm
    private var resetText: String {
        UsageFormatters.resetDateTime(window?.nextResetTime)
    }
}

/// DeepSeek 余额块：标题行显示总余额（与菜单栏圆点同色），下拆赠送 / 充值
private struct BalanceBlock: View {
    let balance: BalanceSummary?
    let threshold: Double

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text("余额")
                    .font(.system(size: 13, weight: .semibold))
                Spacer(minLength: 8)
                Text(balance?.displayText ?? "¥--")
                    .font(.system(size: 13, weight: .semibold, design: .rounded).monospacedDigit())
                    .foregroundStyle(balanceColor(for: balance, threshold: threshold))
            }
            Grid(alignment: .leading, horizontalSpacing: 10, verticalSpacing: 2) {
                GridRow {
                    Text("赠送")
                        .font(.system(size: 12))
                        .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    Text(balance.map { BalanceSummary.amountText($0.granted) } ?? "--")
                        .font(.system(size: 12).monospacedDigit())
                        .gridColumnAlignment(.trailing)
                }
                GridRow {
                    Text("充值")
                        .font(.system(size: 12))
                        .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    Text(balance.map { BalanceSummary.amountText($0.toppedUp) } ?? "--")
                        .font(.system(size: 12).monospacedDigit())
                        .gridColumnAlignment(.trailing)
                }
                if balance?.isAvailable == false {
                    GridRow {
                        Text("状态")
                            .font(.system(size: 12))
                            .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                        Text("不可用")
                            .font(.system(size: 12))
                            .foregroundStyle(.red)
                            .gridColumnAlignment(.trailing)
                    }
                }
            }
        }
    }
}
