// A person at this Mac: reads the screen, clicks on words, types, turns the wheel.
import Cocoa
import Vision
let a = CommandLine.arguments
func words() -> [(String, CGRect)] {
  let p = Process(); p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture"); p.arguments = ["-x", "/tmp/hand.png"]
  try! p.run(); p.waitUntilExit()
  let image = NSImage(contentsOfFile: "/tmp/hand.png")!.cgImage(forProposedRect: nil, context: nil, hints: nil)!
  let r = VNRecognizeTextRequest(); r.recognitionLevel = .accurate; r.usesLanguageCorrection = false
  try! VNImageRequestHandler(cgImage: image).perform([r])
  let s = CGDisplayBounds(CGMainDisplayID())
  return (r.results ?? []).compactMap { o in
    guard let t = o.topCandidates(1).first else { return nil }
    let b = o.boundingBox
    return (t.string, CGRect(x: b.minX * s.width, y: (1 - b.maxY) * s.height, width: b.width * s.width, height: b.height * s.height)) }
}
func click(_ p: CGPoint) {
  for t in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
    CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap); usleep(120_000) }
}
switch a[1] {
case "read": for (t, b) in words() { print("\(Int(b.midX)),\(Int(b.midY)) \(t)") }
case "press": // text [which one, from the end when negative]
  let hits = words().filter { a.count > 3 && a[3] == "in" ? $0.0.contains(a[2]) : $0.0.trimmingCharacters(in: .whitespaces) == a[2] }
  guard let h = (a.contains("left") ? hits.min { $0.1.midX < $1.1.midX } : hits.last) else { print("NOT ON THE SCREEN: \(a[2])"); exit(1) }
  print("click \(a[2]) at \(Int(h.1.midX)),\(Int(h.1.midY))"); click(CGPoint(x: h.1.midX, y: h.1.midY))
case "at": click(CGPoint(x: Double(a[2])!, y: Double(a[3])!))
case "wheel":
  let p = CGPoint(x: Double(a[2])!, y: Double(a[3])!)
  CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap)
  for _ in 0..<Int(a[4])! { CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -120, wheel2: 0, wheel3: 0)!.post(tap: .cghidEventTap); usleep(20_000) }
case "type":
  for c in a[2].utf16 { var u = c
    for down in [true, false] { let e = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)!; e.keyboardSetUnicodeString(stringLength: 1, unicodeString: &u); e.post(tap: .cghidEventTap); usleep(15_000) } }
case "key": for down in [true, false] { CGEvent(keyboardEventSource: nil, virtualKey: UInt16(a[2])!, keyDown: down)!.post(tap: .cghidEventTap) }
default: exit(2) }
