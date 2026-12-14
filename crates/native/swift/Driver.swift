#if canImport(Darwin)
import Darwin
#else
import Glibc
#endif

// Suppress upstream diagnostics without redirecting the host MCP process.
func print(_ message: @autoclosure () -> String) {}
import Foundation

private enum Failure: Error { case invalid, unavailable, rejected }

private struct Request: Decodable {
    let op: String
    let from, to: [Double]?
    let holdMs: UInt64?
    let text: String?
}

// Framework diagnostics may write to stdout. Keep the protocol on its own descriptor.
private struct Output {
    let file: FileHandle

    init() throws {
        let fd = dup(STDOUT_FILENO)
        guard fd >= 0, dup2(STDERR_FILENO, STDOUT_FILENO) >= 0 else { throw Failure.unavailable }
        file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    }

    func send(_ data: Data) throws {
        guard var length = UInt32(exactly: data.count)?.bigEndian else { throw Failure.invalid }
        try file.write(contentsOf: Data(bytes: &length, count: 4))
        try file.write(contentsOf: data)
    }

    func ready(_ mode: String, _ id: String) throws {
        try send(JSONSerialization.data(withJSONObject: ["mode": mode, "device": id, "protocol": 1]))
    }
}

private func gesture(_ request: Request, _ hid: HIDInjector) async throws {
    guard let from = request.from, let delay = request.holdMs, (8...100).contains(delay)
    else { throw Failure.invalid }
    let to = request.to ?? from
    guard [from, to].allSatisfy({ $0.count == 2 && $0.allSatisfy { (0...1).contains($0) } })
    else { throw Failure.invalid }

    let steps = request.to == nil ? 1 : 12
    func event(_ kind: String, _ index: Int) async -> Bool {
        let t = Double(index) / Double(steps)
        return await hid.sendTouch(type: kind, x: from[0] + t * (to[0] - from[0]),
                                   y: from[1] + t * (to[1] - from[1]), screenWidth: 1, screenHeight: 1)
    }
    guard await event("begin", 0) else { throw Failure.rejected }
    for i in 1...steps {
        try await Task.sleep(nanoseconds: delay * 1_000_000)
        if !(await event(i == steps ? "end" : "move", i)) {
            if i < steps { _ = await event("end", i) }
            throw Failure.rejected
        }
    }
}

// US keyboard usages 4...56. Usage 50 is reserved for the non-US layout.
private let keys: [UInt8: (UInt32, Bool)] = {
    var result: [UInt8: (UInt32, Bool)] = [:]
    for (shift, row) in [
        (false, "abcdefghijklmnopqrstuvwxyz1234567890"),
        (true, "ABCDEFGHIJKLMNOPQRSTUVWXYZ!@#$%^&*()")
    ] {
        for (i, byte) in row.utf8.enumerated() { result[byte] = (UInt32(i + 4), shift) }
    }
    let codes: [UInt32] = [45,46,47,48,49,51,52,53,54,55,56]
    for (shift, row) in [(false, "-=[]\\;'`,./"), (true, "_+{}|:\"~<>?")] {
        for (code, byte) in zip(codes, row.utf8) { result[byte] = (code, shift) }
    }
    result[32] = (44, false)
    return result
}()

private func typeText(_ request: Request, _ hid: HIDInjector) async throws {
    guard let text = request.text, (1...1024).contains(text.utf8.count),
          text.utf8.allSatisfy({ keys[$0] != nil }) else { throw Failure.invalid }
    func key(_ usage: UInt32, _ direction: String) async -> Bool {
        let sent = await hid.sendKey(type: direction, usage: usage)
        try? await Task.sleep(nanoseconds: 4_000_000)
        return sent
    }
    for byte in text.utf8 {
        guard let (usage, shift) = keys[byte] else { throw Failure.invalid }
        if shift { guard await key(225, "down") else { throw Failure.rejected } }
        let down = await key(usage, "down")
        let up = await key(usage, "up")
        let released = shift ? await key(225, "up") : true
        guard down && up && released else { throw Failure.rejected }
    }
    try await Task.sleep(nanoseconds: 50_000_000)
}

private func validate(_ id: String) throws {
    #if SIMGLEIS_TEST_DOUBLE
    guard !id.isEmpty else { throw Failure.invalid }
    #else
        SimFrameworks.load()
        guard let device = FrameCapture.findSimDevice(udid: id),
              device.value(forKey: "stateString") as? String == "Booted",
              let model = device.value(forKey: "deviceType") as? NSObject,
              let name = model.value(forKey: "identifier") as? String,
              name.hasPrefix("com.apple.CoreSimulator.SimDeviceType.iPhone-"),
              !name.contains("Duo") else { throw Failure.unavailable }
    #endif
}

private func snapshot(_ id: String) throws -> Data {
    #if canImport(ObjectiveC)
    return try autoreleasepool { try AccessibilityBridge.shared.describeUI(udid: id) }
    #else
    return try AccessibilityBridge.shared.describeUI(udid: id)
    #endif
}

private actor Control {
    nonisolated let id: String
    private let hid = HIDInjector()
    private var connected = false
    init(_ id: String) { self.id = id }
    func close() async { await hid.close() }

    func input(_ request: Request) async throws {
        if !connected {
            try await hid.setup(deviceUDID: id, duoHelper: "")
            connected = true
        }
        switch request.op {
        case "touch": try await gesture(request, hid)
        case "type": try await typeText(request, hid)
        default: throw Failure.invalid
        }
    }
}

private func control(_ id: String, _ output: Output) async throws {
    let device = Control(id)
    let decoder = JSONDecoder()
    try output.ready("control", id)
    while let line = readLine() {
        guard line.utf8.count <= 65536 else { throw Failure.invalid }
        let request = try decoder.decode(Request.self, from: Data(line.utf8))
        if request.op == "ax" {
            try output.send(snapshot(id))
            continue
        }
        try await device.input(request)
        try output.send(Data(#"{"ok":true}"#.utf8))
    }
    await device.close()
}

private func video(_ id: String, _ output: Output) async throws {
    let engine = CaptureEngine(deviceUDID: id)
    try await engine.start()
    try output.ready("video", id)
    let stop = await engine.addMJPEGConsumer { _, data in
        do { try output.send(data) } catch { exit(1) }
    }
    // A blocking read must not occupy the last available capture worker.
    await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
        DispatchQueue.global().async {
            _ = readLine()
            done.resume()
        }
    }
    await stop()
    await engine.stop()
}

public enum Driver {
    public static func main() async throws {
        let args = CommandLine.arguments
        if args.count == 2 && args[1] == "--version" {
            Swift.print("simgleis-native 1")
            return
        }
        guard args.count == 3 else { throw Failure.invalid }
        let output = try Output()
        let id = args[2]
        try validate(id)
        switch args[1] {
        case "control": try await control(id, output)
        case "video": try await video(id, output)
        default: throw Failure.invalid
        }
    }
}

// See include/simgleis.h. The caller serializes control operations per device.
public typealias Reply = @convention(c) (UInt64, Int32, UnsafePointer<UInt8>?, UInt) -> Void

private func deliver(_ data: Data, _ token: UInt64, _ reply: Reply) {
    data.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) in
        reply(token, 0, bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count))
    }
}

@_cdecl("sg_version")
public func sgVersion() -> UInt32 { 1 }

@_cdecl("sg_open")
public func sgOpen(_ ptr: UnsafePointer<CChar>) -> UInt {
    let id = String(cString: ptr)
    do {
        #if canImport(ObjectiveC)
        try autoreleasepool { try validate(id) }
        #else
        try validate(id)
        #endif
    } catch { return 0 }
    return UInt(bitPattern: Unmanaged.passRetained(Control(id)).toOpaque())
}

private func handle(_ raw: UInt) -> Unmanaged<Control> {
    Unmanaged.fromOpaque(UnsafeRawPointer(bitPattern: raw)!)
}

@_cdecl("sg_close")
public func sgClose(_ raw: UInt) {
    let device = handle(raw).takeRetainedValue()
    Task.detached { await device.close() }
}

@_cdecl("sg_request")
public func sgRequest(_ raw: UInt, _ token: UInt64, _ op: Int32,
                      _ x: Double, _ y: Double, _ ex: Double, _ ey: Double, _ delay: UInt32,
                      _ text: UnsafePointer<UInt8>?, _ length: UInt, _ reply: @escaping Reply) {
    let device = handle(raw).takeUnretainedValue()
    let request: Request
    switch op {
    case 1:
        // AX can block. Keep it off the cooperative Swift and Tokio executors.
        DispatchQueue.global(qos: .userInitiated).async {
            do { deliver(try snapshot(device.id), token, reply) }
            catch { reply(token, 1, nil, 0) }
        }
        return
    case 2, 3:
        request = Request(op: "touch", from: [x, y], to: op == 3 ? [ex, ey] : nil,
                          holdMs: UInt64(delay), text: nil)
    case 4:
        guard let text, (1...1024).contains(length) else { reply(token, 1, nil, 0); return }
        let value = String(decoding: UnsafeBufferPointer(start: text, count: Int(length)), as: UTF8.self)
        request = Request(op: "type", from: nil, to: nil, holdMs: nil, text: value)
    default: reply(token, 1, nil, 0); return
    }
    Task.detached(priority: .userInitiated) {
        do { try await device.input(request); reply(token, 0, nil, 0) }
        catch { reply(token, 1, nil, 0) }
    }
}

private final class Subscription {
    let end: AsyncStream<Void>.Continuation

    init(_ id: String, _ token: UInt64, _ frame: @escaping Reply) {
        let (events, continuation) = AsyncStream<Void>.makeStream()
        end = continuation
        Task.detached {
            let engine = CaptureEngine(deviceUDID: id)
            do {
                try await engine.start()
                let stop = await engine.addMJPEGConsumer { _, data in deliver(data, token, frame) }
                for await _ in events { break }
                await stop()
            } catch { frame(token, 1, nil, 0) }
            await engine.stop()
        }
    }
}

@_cdecl("sg_video_start")
public func sgVideoStart(_ raw: UInt, _ token: UInt64, _ frame: @escaping Reply) -> UInt {
    let id = handle(raw).takeUnretainedValue().id
    return UInt(bitPattern: Unmanaged.passRetained(Subscription(id, token, frame)).toOpaque())
}

@_cdecl("sg_video_stop")
public func sgVideoStop(_ raw: UInt) {
    let stream = Unmanaged<Subscription>.fromOpaque(UnsafeRawPointer(bitPattern: raw)!).takeRetainedValue()
    stream.end.finish()
}
