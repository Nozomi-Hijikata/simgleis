// Minimal synchronous Swift comparison for examples/direct.rs, without actor or IPC work.
import Foundation

public typealias Mouse = @convention(c) (UnsafeRawPointer, UnsafeRawPointer?, UInt32, Int32,
                                        Double, Double, UInt32) -> UnsafeMutableRawPointer?
public typealias Key = @convention(c) (UInt32, UInt32) -> UnsafeMutableRawPointer?

@_cdecl("bench_make")
public func make(_ mouse: Mouse, _ key: Key, _ op: Int32, _ x: Double, _ y: Double) -> UnsafeMutableRawPointer? {
    if op > 2 { return key(4, UInt32(op - 2)) }
    var point = CGPoint(x: x, y: y)
    return mouse(&point, nil, 0x32, op, 1.0, 1.0, 0)
}
