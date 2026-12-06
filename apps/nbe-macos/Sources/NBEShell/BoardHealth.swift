import Darwin
import Foundation
import IOKit
import NBEProtocol

/// Board v2's health panel (PR 3b): what the engine and the machine are
/// carrying, and every source with its state. Pure: the view draws these.
public enum BoardHealth {
    /// A load reading, the words to show and the role that colors them.
    public struct Load: Equatable, Sendable {
        public let label: String
        public let value: String
        /// What the number measures, said on the panel (the operator's ask).
        public let means: String
        /// 0...1 of the bar, or nil with no bar.
        public let fraction: Double?
        public let role: BoardRole
    }

    /// A measured value, or nil for the -1 sentinel and an absent field.
    static func measured(_ v: Double?) -> Double? {
        guard let v, v >= 0 else { return nil }
        return v
    }

    /// The frame-work warning and fault lines, as fractions of the budget.
    public static let frameWarn = 0.75
    public static let frameFault = 1.0

    /// The engine's frame work against the frame budget (1000 / rate): the
    /// worst frame decides the color, since one frame over budget is a drop.
    public static func frameWork(_ t: Telemetry, rate: Double) -> Load {
        let budget = 1000 / max(rate, 1)
        guard let worst = measured(t.frameWorkMsMax) else {
            return Load(label: "FRAME", value: "not measured", means: "render thread, ms per frame", fraction: nil, role: .neutral)
        }
        let mean = measured(t.frameWorkMsMean)
        let f = worst / budget
        let role: BoardRole = f >= frameFault ? .fault : f >= frameWarn ? .warning : .neutral
        let value = (mean.map { String(format: "%.1f avg · ", $0) } ?? "") + String(format: "%.1f max / %.1f ms", worst, budget)
        return Load(label: "FRAME", value: value, means: "render thread wall time, not GPU", fraction: min(f, 1), role: role)
    }

    /// The engine process's CPU, percent of one core (200 = two cores).
    public static func engineCPU(_ t: Telemetry) -> Load {
        guard let pct = measured(t.engineCpuPercent) else {
            return Load(label: "ENGINE CPU", value: "not measured", means: "engine process, % of one core", fraction: nil, role: .neutral)
        }
        return Load(label: "ENGINE CPU", value: String(format: "%.0f %%", pct), means: "engine process, % of one core", fraction: nil, role: .neutral)
    }

    /// The whole Mac's CPU, 0...100 across every core (the board runs here
    /// too). Yellow from 85 %: the engine competes for what is left.
    public static func machineCPU(_ pct: Double?) -> Load {
        guard let pct else {
            return Load(label: "MAC CPU", value: "not measured", means: "whole machine, all cores", fraction: nil, role: .neutral)
        }
        return Load(
            label: "MAC CPU", value: String(format: "%.0f %%", pct), means: "whole machine, all cores",
            fraction: min(pct / 100, 1), role: pct >= 85 ? .warning : .neutral)
    }

    /// The record target's free space, by the banner's thresholds (the
    /// banner shows it only when low; the panel always does).
    public static func disk(_ t: Telemetry) -> Load {
        let d = BannerTiles.all([.disk], status: StatusSnapshot(), telemetry: t).first
        return Load(label: "DISK", value: d?.value ?? "—", means: "record target, free space", fraction: nil, role: d?.role ?? .neutral)
    }

    /// The stream's transport and buffer.
    public static func network(_ t: Telemetry) -> Load {
        let n = BannerTiles.all([.network], status: StatusSnapshot(), telemetry: t).first
        return Load(label: "NETWORK", value: n?.value ?? "—", means: "stream transport", fraction: nil, role: n?.role ?? .neutral)
    }

    /// The engine's GPU and how busy it is (the 2026-12-05 ruling: label
    /// each tile for what it measures on the selected GPU). Busy % is the
    /// whole GPU, every app on it, from the IORegistry; it works on both
    /// GPUs. Yellow from 85 %.
    public static func gpu(_ t: Telemetry, busy: [GpuBusy.Reading]) -> Load {
        guard let g = t.gpu, g.adapter != "none" else {
            return Load(label: "GPU", value: "not reported", means: "the engine's GPU, busy % across all apps", fraction: nil, role: .neutral)
        }
        let name = g.adapter.replacingOccurrences(of: "AMD ", with: "").replacingOccurrences(of: "Intel(R) ", with: "")
        let pct = GpuBusy.percent(kind: g.kind, in: busy)
        let value = name + (pct.map { String(format: " · %.0f %% busy", $0) } ?? "")
        return Load(
            label: "GPU", value: value, means: "\(g.kind) GPU; busy %: the whole GPU, all apps (IORegistry)",
            fraction: pct.map { min($0 / 100, 1) }, role: (pct ?? 0) >= 85 ? .warning : .neutral)
    }

    /// The scene the View plays: its `sceneRef`, else the item's own id.
    public static func activeScene(status: StatusSnapshot, show: ShowStateView?) -> String? {
        guard let view = status.viewItem else { return nil }
        let item = show?.rundown?.items.first { $0.id == view }
        return item?.sceneRef ?? view
    }

    /// The panel's meters: the buses an operator listens for, by what they
    /// carry. `clip` is the active scene's audio.
    public static let meters: [(bus: String, label: String)] = [
        ("master", "program"), ("clip", "scene"), ("mic", "mic"), ("sfx", "sfx"),
    ]

    /// Every live source with its state and freshness: the banner's own
    /// tiles for cameras, guests and the host mic, so the panel and the
    /// banner never disagree.
    public static func sources(status: StatusSnapshot, telemetry: Telemetry) -> [BannerTile] {
        BannerTiles.compute([.hostMic, .guests, .cameras], status: status, telemetry: telemetry)
    }
}

/// The whole machine's CPU busy share between two reads of the kernel's
/// tick counters (`host_statistics`, HOST_CPU_LOAD_INFO). The first read
/// only samples.
public final class MachineCPU: @unchecked Sendable {
    private var last: (busy: UInt64, total: UInt64)?
    private let lock = NSLock()

    public init() {}

    /// Busy percent since the previous call, nil on the first.
    public func sample() -> Double? {
        guard let now = Self.ticks() else { return nil }
        lock.lock(); defer { lock.unlock() }
        defer { last = now }
        guard let prev = last else { return nil }
        return Self.percent(from: prev, to: now)
    }

    /// Busy over total between two counter reads, percent; nil when the
    /// counters did not advance.
    public static func percent(from a: (busy: UInt64, total: UInt64), to b: (busy: UInt64, total: UInt64)) -> Double? {
        guard b.total > a.total, b.busy >= a.busy else { return nil }
        return Double(b.busy - a.busy) / Double(b.total - a.total) * 100
    }

    static func ticks() -> (busy: UInt64, total: UInt64)? {
        var info = host_cpu_load_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<host_cpu_load_info_data_t>.size / MemoryLayout<integer_t>.size)
        let rc = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                host_statistics(mach_host_self(), HOST_CPU_LOAD_INFO, $0, &count)
            }
        }
        guard rc == KERN_SUCCESS else { return nil }
        let user = UInt64(info.cpu_ticks.0), system = UInt64(info.cpu_ticks.1)
        let idle = UInt64(info.cpu_ticks.2), nice = UInt64(info.cpu_ticks.3)
        return (user + system + nice, user + system + idle + nice)
    }
}

/// Whole-GPU busy %, per GPU, from the IORegistry (IOAccelerator's
/// PerformanceStatistics "Device Utilization %"): no root, no permission;
/// the board runs on the engine's Mac. The GPU investigation of 2026-12-05
/// matched these to Metal's devices (the accelerator's registry id is the
/// MTLDevice's registryID).
public enum GpuBusy {
    public struct Reading: Equatable, Sendable {
        /// The accelerator's class, e.g. IntelAccelerator,
        /// AMDRadeonX4000_AMDBaffinGraphicsAccelerator.
        public let accelerator: String
        public let percent: Double

        public init(accelerator: String, percent: Double) {
            self.accelerator = accelerator
            self.percent = percent
        }
    }

    /// The busy % of the engine's GPU, by its kind: integrated is Intel's
    /// accelerator, discrete the other vendors'. Several entries for one GPU:
    /// the highest.
    public static func percent(kind: String, in readings: [Reading]) -> Double? {
        let intel = { (r: Reading) in r.accelerator.localizedCaseInsensitiveContains("Intel") }
        let mine: [Reading]
        switch kind {
        case "integrated": mine = readings.filter(intel)
        case "discrete": mine = readings.filter { !intel($0) }
        default: return nil
        }
        return mine.map(\.percent).max()
    }

    /// Every accelerator's reading now.
    public static func read() -> [Reading] {
        var out: [Reading] = []
        var iterator: io_iterator_t = 0
        guard IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching("IOAccelerator"), &iterator) == KERN_SUCCESS else { return out }
        defer { IOObjectRelease(iterator) }
        var service = IOIteratorNext(iterator)
        while service != 0 {
            defer { IOObjectRelease(service); service = IOIteratorNext(iterator) }
            var name = [CChar](repeating: 0, count: 128)
            IOObjectGetClass(service, &name)
            guard let stats = IORegistryEntryCreateCFProperty(service, "PerformanceStatistics" as CFString, kCFAllocatorDefault, 0)?
                .takeRetainedValue() as? [String: Any],
                let pct = (stats["Device Utilization %"] as? NSNumber)?.doubleValue
            else { continue }
            out.append(Reading(accelerator: String(cString: name), percent: pct))
        }
        return out
    }
}
