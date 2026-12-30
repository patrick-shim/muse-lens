// A person at this Mac: reads the screen, clicks on words, types, turns the wheel.
import Cocoa
import Vision
let a = CommandLine.arguments
func words() -> [(String, CGRect)] {
  let p = Process(); p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture"); p.arguments = ["-x", "/tmp/hand.png"]
  try! p.run(); p.waitUntilExit()
  let image = NSImage(contentsOfFile: "/tmp/hand.png")!.cgImage(forProposedRect: nil, context: nil, hints: nil)!
  let r = VNRecognizeTextRequest(); r.recognitionLevel = .accurate; r.usesLanguageCorrection = false; r.recognitionLanguages = ["en-US", "ko-KR"]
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
  let hits = words().filter { a.count > 3 && a[3] == "in" ? $0.0.contains(a[2]) : a[2].split(separator: "|").map(String.init).contains($0.0.trimmingCharacters(in: .whitespaces)) }
  guard let h = (a.contains("left") ? hits.min { $0.1.midX < $1.1.midX } : hits.last) else { print("NOT ON THE SCREEN: \(a[2])"); exit(1) }
  print("click \(a[2]) at \(Int(h.1.midX)),\(Int(h.1.midY))"); click(CGPoint(x: h.1.midX, y: h.1.midY))
case "drag": // an icon onto another one of the same row; the names stand below them
  let all = words()
  guard let to = all.first(where: { $0.0 == a[3] && $0.1.minX < 700 }), let from = all.first(where: { $0.0 == a[2] && abs($0.1.midY - to.1.midY) < 8 }) else { print("NOTHING TO DRAG"); exit(1) }
  let p = CGPoint(x: from.1.midX, y: from.1.midY - 36), q = CGPoint(x: to.1.midX, y: to.1.midY - 36)
  func post(_ t: CGEventType, _ at: CGPoint) { CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: at, mouseButton: .left)!.post(tap: .cghidEventTap) }
  post(.mouseMoved, p); usleep(300_000); post(.leftMouseDown, p); usleep(400_000)
  for i in 1...40 { let f = Double(i) / 40; post(.leftMouseDragged, CGPoint(x: p.x + (q.x - p.x) * f, y: p.y + (q.y - p.y) * f)); usleep(25_000) }
  usleep(700_000); post(.leftMouseUp, q); print("dragged \(p) to \(q)")
case "at": click(CGPoint(x: Double(a[2])!, y: Double(a[3])!))
case "wheel":
  let p = CGPoint(x: Double(a[2])!, y: Double(a[3])!)
  CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap)
  for _ in 0..<Int(a[4])! { CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -120, wheel2: 0, wheel3: 0)!.post(tap: .cghidEventTap); usleep(20_000) }
case "type":
  for c in a[2].utf16 { var u = c
    for down in [true, false] { let e = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)!; e.flags = []; e.keyboardSetUnicodeString(stringLength: 1, unicodeString: &u); e.post(tap: .cghidEventTap); usleep(60_000) } }
case "key": for down in [true, false] { let e = CGEvent(keyboardEventSource: nil, virtualKey: UInt16(a[2])!, keyDown: down)!
  if a.count > 3 { e.flags = a[3] == "shift" ? .maskShift : .maskCommand } else { e.flags = [] }; e.post(tap: .cghidEventTap); usleep(80_000) }
default: exit(2) }
