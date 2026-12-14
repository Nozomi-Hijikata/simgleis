// Linux fixtures. The real driver, including HID sequencing, is compiled unchanged.
import Foundation

actor HIDInjector {
    private var id: String?
    private var touches = 0
    private var keys: [UInt32] = []
    private var presses = [225,11,8,15,15,18,225,30,44,30,31,32].makeIterator()

    func setup(deviceUDID: String, duoHelper: String) throws {
        precondition(id == nil)
        id = deviceUDID
    }
    func sendKey(type: String, usage: UInt32) -> Bool {
        // Verify the shift state and complete down/up sequence of "Hello! 123".
        guard touches == 15, id == "one" else { return false }
        if type == "up" {
            guard keys.popLast() == usage else { return false }
            return true
        }
        guard presses.next() == Int(usage) else { return false }
        keys.append(usage)
        return true
    }
    func sendTouch(type: String, x: Double, y: Double, screenWidth: Int, screenHeight: Int) -> Bool {
        guard id == "one", x == 0.5, screenWidth == 1, screenHeight == 1 else { return false }
        defer { touches += 1 }
        switch touches {
        case 0: return type == "begin" && y == 0.5
        case 1: return type == "end" && y == 0.5
        case 2: return type == "begin" && y == 0.8
        case 3...13: return type == "move" && abs(y - (0.8 - Double(touches - 2) * 0.05)) < 0.00001
        case 14: return type == "end" && abs(y - 0.2) < 0.00001
        default: return false
        }
    }
    func close() {}
}

struct AccessibilityBridge {
    static let shared = Self()
    func describeUI(udid: String) throws -> Data {
        print("This diagnostic must stay out of stdout")
        return Data(#"[{"AXUniqueId":"\#(udid).open","children":[]}]"#.utf8)
    }
}

actor CaptureEngine {
    init(deviceUDID: String) {}
    func start() async throws {}
    func addMJPEGConsumer(_ frame: @escaping @Sendable (Int, Data) async -> Void) -> @Sendable () async -> Void {
        let task = Task {
            while !Task.isCancelled {
                await frame(0, Data([255, 216, 42, 255, 217]))
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
        }
        return { task.cancel() }
    }
    func stop() {}
}
