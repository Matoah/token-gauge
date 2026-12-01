import SwiftUI

/// 当前时间在配额窗口内已走过的比例 [0, 1]；无重置时间或窗口非法时返回 nil
func windowElapsedFraction(nextResetTime: Date?, windowMinutes: Double, now: Date = Date()) -> Double? {
    guard let reset = nextResetTime, windowMinutes > 0 else { return nil }
    let windowSeconds = windowMinutes * 60
    let remaining = reset.timeIntervalSince(now)
    let elapsed = min(max(windowSeconds - remaining, 0), windowSeconds)
    return elapsed / windowSeconds
}

// MARK: - 智谱AI 图表页

/// 智谱AI 图表页：并排展示 5 小时与周额度两个环形仪表盘，环下附积分与重置时间
struct ZhipuChartContent: View {
    let usage: UsageSummary?
    let scheme: ColorDisplayScheme
    let usageScheme: UsageDisplayScheme

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            ZhipuRingCard(
                title: "5小时额度",
                detail: usage?.fiveHour,
                scheme: scheme,
                usageScheme: usageScheme,
                windowMinutes: UsageSummary.fiveHourWindowMinutes
            )
            ZhipuRingCard(
                title: "周额度",
                detail: usage?.weekly,
                scheme: scheme,
                usageScheme: usageScheme,
                windowMinutes: UsageSummary.weeklyWindowMinutes
            )
        }
    }
}

private struct ZhipuRingCard: View {
    let title: String
    let detail: QuotaDetail?
    let scheme: ColorDisplayScheme
    let usageScheme: UsageDisplayScheme
    let windowMinutes: Double

    var body: some View {
        VStack(spacing: 6) {
            QuotaRingGauge(
                progress: progressFraction,
                percentText: detail.map { "\($0.displayPercent(scheme: usageScheme))%" } ?? "--%",
                subLabel: usageScheme == .used ? "已用" : "剩余",
                color: usageColor(for: detail, scheme: scheme, windowMinutes: windowMinutes),
                timeMarkerFraction: timeMarkerFraction,
                diameter: 74,
                lineWidth: 7,
                valueFontSize: 15,
                subFontSize: 9
            )
            Text(title)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(Color(nsColor: .labelColor))
                .lineLimit(1)
            VStack(spacing: 2) {
                Text("积分 \(pointsText)")
                    .font(.system(size: 10.5).monospacedDigit())
                    .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    .lineLimit(1)
                    .minimumScaleFactor(0.55)
                Text("重置 \(UsageFormatters.shortResetDateTime(detail?.nextResetTime))")
                    .font(.system(size: 10.5).monospacedDigit())
                    .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 8)
        .padding(.horizontal, 5)
        .background(
            RoundedRectangle(cornerRadius: 8)
                .fill(Color.primary.opacity(0.05))
        )
    }

    private var progressFraction: Double {
        guard let detail else { return 0 }
        return Double(detail.displayPercent(scheme: usageScheme)) / 100.0
    }

    private var timeMarkerFraction: Double? {
        guard scheme == .progress, detail != nil,
              let elapsed = windowElapsedFraction(nextResetTime: detail?.nextResetTime, windowMinutes: windowMinutes)
        else { return nil }
        return usageScheme == .used ? elapsed : (1.0 - elapsed)
    }

    private var pointsText: String {
        guard let detail else { return "--" }
        return "\(UsageFormatters.thousands(detail.currentValue))/\(UsageFormatters.thousands(detail.usage))"
    }
}

// MARK: - OpenCode Go 图表页

/// OpenCode Go 图表页：上方并排 5 小时 / 周 / 月三个环形仪表盘，下方紧凑明细列出状态与重置时间
struct OpenCodeGoChartContent: View {
    let usage: OpenCodeGoSummary?
    let scheme: ColorDisplayScheme
    let usageScheme: UsageDisplayScheme

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .top, spacing: 8) {
                OpenCodeGoRingColumn(
                    title: "5小时",
                    window: usage?.rolling,
                    scheme: scheme,
                    usageScheme: usageScheme,
                    windowMinutes: OpenCodeGoSummary.rollingWindowMinutes
                )
                OpenCodeGoRingColumn(
                    title: "周额度",
                    window: usage?.weekly,
                    scheme: scheme,
                    usageScheme: usageScheme,
                    windowMinutes: OpenCodeGoSummary.weeklyWindowMinutes
                )
                OpenCodeGoRingColumn(
                    title: "月额度",
                    window: usage?.monthly,
                    scheme: scheme,
                    usageScheme: usageScheme,
                    windowMinutes: OpenCodeGoSummary.monthlyWindowMinutes
                )
            }
            Divider()
            Grid(alignment: .leading, horizontalSpacing: 8, verticalSpacing: 4) {
                openCodeGoDetailRow(title: "5小时", window: usage?.rolling)
                openCodeGoDetailRow(title: "周额度", window: usage?.weekly)
                openCodeGoDetailRow(title: "月额度", window: usage?.monthly)
            }
        }
    }

    @ViewBuilder
    private func openCodeGoDetailRow(title: String, window: OpenCodeGoWindowDetail?) -> some View {
        GridRow {
            Text(title)
                .font(.system(size: 11))
                .foregroundStyle(Color(nsColor: .secondaryLabelColor))
            Text(window?.statusText ?? "--")
                .font(.system(size: 11))
                .foregroundStyle(window?.status == "ok" || window?.status == nil
                                 ? Color(nsColor: .labelColor) : Color.orange)
            Text(UsageFormatters.resetDateTime(window?.nextResetTime))
                .font(.system(size: 11).monospacedDigit())
                .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
    }
}

private struct OpenCodeGoRingColumn: View {
    let title: String
    let window: OpenCodeGoWindowDetail?
    let scheme: ColorDisplayScheme
    let usageScheme: UsageDisplayScheme
    let windowMinutes: Double

    var body: some View {
        VStack(spacing: 5) {
            QuotaRingGauge(
                progress: progressFraction,
                percentText: window?.percentText(scheme: usageScheme) ?? "--%",
                subLabel: usageScheme == .used ? "已用" : "剩余",
                color: windowColor(for: window, scheme: scheme, windowMinutes: windowMinutes),
                timeMarkerFraction: timeMarkerFraction,
                diameter: 64,
                lineWidth: 6,
                valueFontSize: 13,
                subFontSize: 8.5
            )
            Text(title)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(Color(nsColor: .labelColor))
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity)
    }

    private var progressFraction: Double {
        guard let percent = window?.percent else { return 0 }
        switch usageScheme {
        case .used: return percent / 100.0
        case .remaining: return max(100.0 - percent, 0) / 100.0
        }
    }

    private var timeMarkerFraction: Double? {
        guard scheme == .progress, window?.percent != nil,
              let elapsed = windowElapsedFraction(nextResetTime: window?.nextResetTime, windowMinutes: windowMinutes)
        else { return nil }
        return usageScheme == .used ? elapsed : (1.0 - elapsed)
    }
}

// MARK: - DeepSeek 图表页

/// DeepSeek 图表页：左侧赠送/充值构成环形图（中心显示总余额与低余额配色），右侧图例，下方低余额水位条
struct DeepSeekChartContent: View {
    let balance: BalanceSummary?
    let threshold: Double

    private static let toppedUpColor = Color.indigo
    private static let grantedColor = Color.mint

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 14) {
                BalanceDonutGauge(
                    balance: balance,
                    threshold: threshold,
                    toppedUpColor: Self.toppedUpColor,
                    grantedColor: Self.grantedColor,
                    diameter: 84,
                    lineWidth: 8.5
                )
                VStack(alignment: .leading, spacing: 6) {
                    legendRow(
                        color: Self.toppedUpColor,
                        label: "充值",
                        value: balance.map { BalanceSummary.amountText($0.toppedUp) } ?? "--"
                    )
                    legendRow(
                        color: Self.grantedColor,
                        label: "赠送",
                        value: balance.map { BalanceSummary.amountText($0.granted) } ?? "--"
                    )
                    if balance?.isAvailable == false {
                        HStack(spacing: 4) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(size: 10))
                            Text("状态：不可用")
                                .font(.system(size: 11, weight: .medium))
                        }
                        .foregroundStyle(.red)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            Divider()
            BalanceThresholdBar(balance: balance, threshold: threshold)
        }
    }

    private func legendRow(color: Color, label: String, value: String) -> some View {
        HStack(spacing: 6) {
            Circle()
                .fill(color)
                .frame(width: 7, height: 7)
            Text(label)
                .font(.system(size: 12))
                .foregroundStyle(Color(nsColor: .secondaryLabelColor))
            Spacer(minLength: 4)
            Text(value)
                .font(.system(size: 12, weight: .medium).monospacedDigit())
                .foregroundStyle(Color(nsColor: .labelColor))
                .lineLimit(1)
        }
    }
}

// MARK: - 通用基础图形组件

/// 通用配额环形仪表盘：支持按进度时间刻度、0% 防圆点残留及超 100% 满环截断
struct QuotaRingGauge: View {
    let progress: Double
    let percentText: String
    let subLabel: String
    let color: Color
    /// 非 nil 时在环轨上绘制周期时间进度刻度（[0, 1]）
    let timeMarkerFraction: Double?
    let diameter: CGFloat
    let lineWidth: CGFloat
    let valueFontSize: CGFloat
    let subFontSize: CGFloat

    var body: some View {
        let ringDiameter = diameter - lineWidth
        let clampedProgress = min(max(progress, 0), 1)
        ZStack {
            Circle()
                .stroke(Color.primary.opacity(0.13), lineWidth: lineWidth)
                .frame(width: ringDiameter, height: ringDiameter)

            if clampedProgress > 0 {
                Circle()
                    .trim(from: 0, to: clampedProgress)
                    .stroke(color, style: StrokeStyle(lineWidth: lineWidth, lineCap: .round))
                    .rotationEffect(.degrees(-90))
                    .frame(width: ringDiameter, height: ringDiameter)
            }

            if let marker = timeMarkerFraction {
                Capsule()
                    .fill(Color(nsColor: .labelColor).opacity(0.85))
                    .frame(width: 2, height: lineWidth + 3)
                    .offset(y: -ringDiameter / 2)
                    .rotationEffect(.degrees(min(max(marker, 0), 1) * 360))
            }

            VStack(spacing: 0) {
                Text(percentText)
                    .font(.system(size: valueFontSize, weight: .semibold, design: .rounded).monospacedDigit())
                    .foregroundStyle(color)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                Text(subLabel)
                    .font(.system(size: subFontSize))
                    .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                    .lineLimit(1)
            }
            .frame(maxWidth: diameter - lineWidth * 2 - 6)
        }
        .frame(width: diameter, height: diameter)
    }
}

/// DeepSeek 余额构成环形图：按充值 / 赠送比例分段，中心展示总余额与低余额配色
private struct BalanceDonutGauge: View {
    let balance: BalanceSummary?
    let threshold: Double
    let toppedUpColor: Color
    let grantedColor: Color
    let diameter: CGFloat
    let lineWidth: CGFloat

    var body: some View {
        let ringDiameter = diameter - lineWidth
        let toppedUp = max(balance?.toppedUp ?? 0, 0)
        let granted = max(balance?.granted ?? 0, 0)
        let sum = toppedUp + granted

        ZStack {
            Circle()
                .stroke(Color.primary.opacity(0.13), lineWidth: lineWidth)
                .frame(width: ringDiameter, height: ringDiameter)

            if sum > 0 {
                if toppedUp > 0 && granted > 0 {
                    let toppedUpFrac = toppedUp / sum
                    let grantedFrac = granted / sum
                    let gap = min(0.012, min(toppedUpFrac, grantedFrac) * 0.25)
                    Circle()
                        .trim(from: gap / 2, to: max(gap / 2, toppedUpFrac - gap / 2))
                        .stroke(toppedUpColor, style: StrokeStyle(lineWidth: lineWidth, lineCap: .butt))
                        .rotationEffect(.degrees(-90))
                        .frame(width: ringDiameter, height: ringDiameter)
                    Circle()
                        .trim(from: toppedUpFrac + gap / 2, to: max(toppedUpFrac + gap / 2, 1.0 - gap / 2))
                        .stroke(grantedColor, style: StrokeStyle(lineWidth: lineWidth, lineCap: .butt))
                        .rotationEffect(.degrees(-90))
                        .frame(width: ringDiameter, height: ringDiameter)
                } else if toppedUp > 0 {
                    Circle()
                        .stroke(toppedUpColor, lineWidth: lineWidth)
                        .frame(width: ringDiameter, height: ringDiameter)
                } else if granted > 0 {
                    Circle()
                        .stroke(grantedColor, lineWidth: lineWidth)
                        .frame(width: ringDiameter, height: ringDiameter)
                }
            }

            VStack(spacing: 1) {
                Text("余额")
                    .font(.system(size: 9))
                    .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                Text(balance?.displayText ?? "¥--")
                    .font(.system(size: 13, weight: .semibold, design: .rounded).monospacedDigit())
                    .foregroundStyle(balanceColor(for: balance, threshold: threshold))
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
            }
            .frame(maxWidth: diameter - lineWidth * 2 - 8)
        }
        .frame(width: diameter, height: diameter)
    }
}

/// DeepSeek 低余额水位条：以 4×阈值为满标尺，在 1×（红/蓝边界）与 3×（蓝/绿边界）处标出刻度线
private struct BalanceThresholdBar: View {
    let balance: BalanceSummary?
    let threshold: Double

    var body: some View {
        let color = balanceColor(for: balance, threshold: threshold)
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text("低余额水位")
                    .font(.system(size: 11))
                    .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                Spacer(minLength: 8)
                HStack(spacing: 4) {
                    Text(bandStatusText)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(color)
                    Text("· 阈值 \(thresholdText)")
                        .font(.system(size: 11).monospacedDigit())
                        .foregroundStyle(Color(nsColor: .secondaryLabelColor))
                }
            }
            GeometryReader { proxy in
                let width = proxy.size.width
                let fillWidth = width * fillFraction
                ZStack(alignment: .leading) {
                    Capsule()
                        .fill(Color.primary.opacity(0.13))
                        .frame(height: 6)
                    if fillWidth > 0 {
                        Capsule()
                            .fill(color)
                            .frame(width: max(fillWidth, 6), height: 6)
                    }
                    if threshold > 0 {
                        // 1× 阈值刻度（25%）与 3× 阈值刻度（75%）
                        Rectangle()
                            .fill(Color(nsColor: .labelColor).opacity(0.35))
                            .frame(width: 1, height: 10)
                            .offset(x: width * 0.25)
                        Rectangle()
                            .fill(Color(nsColor: .labelColor).opacity(0.35))
                            .frame(width: 1, height: 10)
                            .offset(x: width * 0.75)
                    }
                }
                .frame(height: 10)
            }
            .frame(height: 10)
        }
    }

    private var fillFraction: Double {
        guard let balance, balance.total > 0 else { return 0 }
        if threshold <= 0 { return 1.0 }
        return min(balance.total / (threshold * 4.0), 1.0)
    }

    private var bandStatusText: String {
        guard let balance, balance.total >= 0 else { return "暂无数据" }
        switch balance.colorBand(threshold: threshold) {
        case .low: return "低余额"
        case .nearing: return "注意"
        case .plenty: return "充裕"
        }
    }

    private var thresholdText: String {
        let symbol = balance?.currencySymbol ?? "¥"
        let amount = BalanceSummary.amountText(threshold)
        return symbol.isEmpty ? "\(balance?.currency ?? "") \(amount)" : symbol + amount
    }
}
