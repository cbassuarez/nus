// Native icon regression: compare the packaged and post-exit system images,
// plus AppKit's restored default captured immediately before quitting.
import AppKit
import UniformTypeIdentifiers

let arguments = CommandLine.arguments
// The Python check supplies only the PID of its own isolated child process.
if arguments.count == 3 && arguments[1] == "--quit" {
    guard let pid = Int32(arguments[2]), let app = NSRunningApplication(processIdentifier: pid),
        app.bundleIdentifier?.hasPrefix("dev.nus.") == true, app.terminate() else {
        fputs("Could not request native Quit for the test app\n", stderr)
        exit(1)
    }
    exit(0)
}
guard arguments.count >= 5 else {
    fatalError("usage: check-dock-icon.swift bundle.app expected.png terminus.tiff quit-default.tiff...")
}
let bundle = URL(fileURLWithPath: arguments[1])
let size = 256

func pixels(_ image: NSImage) -> [UInt8] {
    var rect = CGRect(x: 0, y: 0, width: size, height: size)
    guard let source = image.cgImage(forProposedRect: &rect, context: nil, hints: nil) else {
        fatalError("Icon has no raster representation")
    }
    var bytes = [UInt8](repeating: 0, count: size * size * 4)
    bytes.withUnsafeMutableBytes { storage in
        let context = CGContext(data: storage.baseAddress, width: size, height: size,
            bitsPerComponent: 8, bytesPerRow: size * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.interpolationQuality = .high
        context.draw(source, in: rect)
    }
    return bytes
}

func load(_ path: String) -> NSImage {
    guard let image = NSImage(contentsOfFile: path) else { fatalError("Cannot load \(path)") }
    return image
}
let expected = pixels(load(arguments[2]))
func pixelError(_ actual: [UInt8], _ reference: [UInt8]) -> Double {
    zip(actual, reference).reduce(0.0) { $0 + abs(Double($1.0) - Double($1.1)) }
        / Double(actual.count) / 255.0
}
func check(_ label: String, _ image: NSImage, against references: [[UInt8]]) {
    let actual = pixels(image)
    let error = references.map { pixelError(actual, $0) }.min()!
    // Different icon resolutions have slightly different antialiased edges.
    // The old protruding n fails by a wide margin (also checked as a fixture).
    if error >= 0.012 {
        fputs("\(label): icon differs from clipped artwork (\(error))\n", stderr)
        exit(1)
    }
    print("PASS \(label): normalized pixel error \(error)")
}
func artwork(_ app: URL) -> NSImage {
    let plist = NSDictionary(contentsOf: app.appendingPathComponent("Contents/Info.plist"))!
    let resource = plist["CFBundleIconFile"] as! String
    return load(app.appendingPathComponent("Contents/Resources/\(resource)").path)
}
check("packaged icon", artwork(bundle), against: [expected])
check("running Terminus icon", load(arguments[3]), against: [expected])

// Finder may scale the artwork onto a system tile. The helper ships the
// identical icon and never changes it at runtime, so it gives us the system
// rendering without relying on the main app's cached icon or an OS version.
let helper = bundle.appendingPathComponent("Contents/Frameworks/nus Helper.app")
check("helper icon", artwork(helper), against: [expected])
let workspace = NSWorkspace.shared
let tile = pixels(workspace.icon(forFile: helper.path))
guard pixelError(tile, pixels(workspace.icon(for: .applicationBundle))) >= 0.012 else {
    fatalError("Helper resolved to the generic application icon")
}
check("system icon after exit", workspace.icon(forFile: bundle.path), against: [tile])
for path in arguments.dropFirst(4) {
    check("restored AppKit icon \(path)", load(path), against: [expected, tile])
}
