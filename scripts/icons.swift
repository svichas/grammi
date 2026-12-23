// Draws the icons of the UI and packs them into a font, so they go through the same text
// pipeline as everything else on screen: no image atlas, sharp at any scale, any color.
//
//   swift scripts/icons.swift assets/fonts/icons.ttf
//
// Each icon is strokes on a 24×24 grid, 2 units wide, with round caps and joins. The first
// glyph is U+E900 and the rest follow in order: keep the list in step with `Icon` in
// crates/app/src/ui.rs.
import CoreGraphics
import Foundation

final class Pen {
    let strokes = CGMutablePath()
    let fills = CGMutablePath()

    func line(_ points: [(Double, Double)], close: Bool = false) {
        strokes.move(to: CGPoint(x: points[0].0, y: points[0].1))
        for point in points.dropFirst() { strokes.addLine(to: CGPoint(x: point.0, y: point.1)) }
        if close { strokes.closeSubpath() }
    }
    func box(_ x0: Double, _ y0: Double, _ x1: Double, _ y1: Double, _ radius: Double) {
        let rect = CGRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0)
        strokes.addRoundedRect(in: rect, cornerWidth: radius, cornerHeight: radius)
    }
    func circle(_ x: Double, _ y: Double, _ radius: Double) {
        strokes.addEllipse(in: CGRect(x: x - radius, y: y - radius, width: 2 * radius, height: 2 * radius))
    }
    func dot(_ x: Double, _ y: Double, _ radius: Double) {
        fills.addEllipse(in: CGRect(x: x - radius, y: y - radius, width: 2 * radius, height: 2 * radius))
    }
    func curve(_ from: (Double, Double), _ a: (Double, Double), _ b: (Double, Double), _ to: (Double, Double)) {
        strokes.move(to: CGPoint(x: from.0, y: from.1))
        strokes.addCurve(
            to: CGPoint(x: to.0, y: to.1), control1: CGPoint(x: a.0, y: a.1),
            control2: CGPoint(x: b.0, y: b.1))
    }

    /// The filled shape as closed polygons, in font units: 40 per grid unit, y up.
    func contours() -> [[(Int, Int)]] {
        let outline = strokes.copy(
            strokingWithWidth: 2, lineCap: .round, lineJoin: .round, miterLimit: 10)
        // One simple shape: overlapping strokes would otherwise be contours over each other.
        let shape = outline.normalized(using: .winding).union(fills, using: .winding)
            .flattened(threshold: 0.03)
        var all: [[(Int, Int)]] = []
        shape.applyWithBlock { element in
            let point = element.pointee.points[0]
            let unit = (Int((point.x * 40).rounded()), Int((960 - point.y * 40).rounded()))
            switch element.pointee.type {
            case .moveToPoint: all.append([unit])
            case .addLineToPoint: if all[all.count - 1].last! != unit { all[all.count - 1].append(unit) }
            default: break
            }
        }
        return all.map { $0.first! == $0.last! ? Array($0.dropLast()) : $0 }.filter { $0.count > 2 }
    }
}

let icons: [(String, (Pen) -> Void)] = [
    ("sidebar", { $0.box(3, 4, 21, 20, 3); $0.line([(9.5, 4), (9.5, 20)]) }),
    ("search", { $0.circle(10.5, 10.5, 6.5); $0.line([(15.5, 15.5), (20.5, 20.5)]) }),
    ("plus", { $0.line([(12, 5), (12, 19)]); $0.line([(5, 12), (19, 12)]) }),
    ("close", { $0.line([(6.5, 6.5), (17.5, 17.5)]); $0.line([(17.5, 6.5), (6.5, 17.5)]) }),
    ("prompt", { $0.line([(5, 6.5), (10.5, 12), (5, 17.5)]); $0.line([(13, 17.5), (19.5, 17.5)]) }),
    ("server", {
        $0.box(3.5, 4, 20.5, 10.8, 2); $0.box(3.5, 13.2, 20.5, 20, 2)
        $0.dot(7.4, 7.4, 1.2); $0.dot(7.4, 16.6, 1.2)
    }),
    ("branch", {
        $0.circle(6.5, 5.5, 2.5); $0.circle(6.5, 18.5, 2.5); $0.circle(17.5, 7.5, 2.5)
        $0.line([(6.5, 8), (6.5, 16)]); $0.curve((17.5, 10), (17.5, 14), (12, 13), (7.6, 16.2))
    }),
    ("clock", { $0.circle(12, 12, 8.5); $0.line([(12, 7), (12, 12), (15.5, 14)]) }),
    ("snippet", { $0.line([(8, 6.5), (3, 12), (8, 17.5)]); $0.line([(16, 6.5), (21, 12), (16, 17.5)]) }),
    ("bolt", { $0.line([(13.5, 3), (5, 13.5), (11.5, 13.5), (10.5, 21), (19, 10.5), (12.5, 10.5)], close: true) }),
    ("up", { $0.line([(6, 15), (12, 9), (18, 15)]) }),
    ("down", { $0.line([(6, 9), (12, 15), (18, 9)]) }),
    ("warning", {
        $0.line([(12, 4), (21, 19.5), (3, 19.5)], close: true)
        $0.line([(12, 10), (12, 13.5)]); $0.dot(12, 16.6, 1.2)
    }),
    ("check", { $0.line([(5, 12.5), (10, 17.5), (19, 7)]) }),
    ("bell", {
        $0.line([(4.5, 17), (19.5, 17)]); $0.line([(10.5, 20.5), (13.5, 20.5)])
        $0.curve((6.5, 17), (6.5, 8), (6.5, 4), (12, 4)); $0.curve((12, 4), (17.5, 4), (17.5, 8), (17.5, 17))
    }),
    ("dots", { $0.dot(5, 12, 1.8); $0.dot(12, 12, 1.8); $0.dot(19, 12, 1.8) }),
    ("sliders", {
        $0.line([(4, 7.5), (12, 7.5)]); $0.circle(15, 7.5, 2.7); $0.line([(18, 7.5), (20, 7.5)])
        $0.line([(4, 16.5), (6, 16.5)]); $0.circle(9, 16.5, 2.7); $0.line([(12, 16.5), (20, 16.5)])
    }),
    ("keyboard", {
        $0.box(2.5, 6, 21.5, 18, 2.5); $0.line([(8.5, 14.3), (15.5, 14.3)])
        for x in [6.8, 10.3, 13.8, 17.3] { $0.dot(x, 10, 1.1) }
    }),
    ("split right", { $0.box(3, 4, 21, 20, 3); $0.line([(12, 4), (12, 20)]) }),
    ("split down", { $0.box(3, 4, 21, 20, 3); $0.line([(3, 12), (21, 12)]) }),
    ("zoom", {
        $0.line([(14, 4), (20, 4), (20, 10)]); $0.line([(20, 4), (13.8, 10.2)])
        $0.line([(10, 20), (4, 20), (4, 14)]); $0.line([(4, 20), (10.2, 13.8)])
    }),
    ("pencil", { $0.line([(4, 20), (5, 15.5), (16, 4.5), (19.5, 8), (8.5, 19)], close: true); $0.line([(13, 7.5), (16.5, 11)]) }),
    ("copy", { $0.box(8.5, 8.5, 20, 20, 2.5); $0.line([(15.5, 5), (14.5, 4), (5, 4), (4, 5), (4, 14.5), (5, 15.5)]) }),
    ("clipboard", { $0.box(5, 5, 19, 20.5, 2.5); $0.box(9, 3, 15, 7, 1.2) }),
    ("clear", {
        $0.line([(4, 14.5), (12.5, 6), (18.5, 12), (12, 18.5), (8, 18.5)], close: true)
        $0.line([(8.3, 10.2), (14.3, 16.2)]); $0.line([(13, 18.5), (20, 18.5)])
    }),
    ("text", {
        $0.line([(3, 18), (8.5, 5), (14, 18)]); $0.line([(5, 13.5), (12, 13.5)])
        $0.line([(16, 18), (18.7, 11), (21.4, 18)]); $0.line([(17, 15.8), (20.4, 15.8)])
    }),
    ("screen", {
        $0.line([(4, 9), (4, 4), (9, 4)]); $0.line([(15, 4), (20, 4), (20, 9)])
        $0.line([(20, 15), (20, 20), (15, 20)]); $0.line([(9, 20), (4, 20), (4, 15)])
    }),
    ("undo", {
        $0.line([(8.5, 4.5), (4, 9), (8.5, 13.5)]); $0.line([(4, 9), (14, 9)])
        $0.curve((14, 9), (21, 9), (21, 19.5), (14, 19.5)); $0.line([(14, 19.5), (9, 19.5)])
    }),
    ("panes", { $0.box(3, 4, 21, 20, 3); $0.line([(9, 4), (9, 20)]); $0.line([(15, 4), (15, 20)]) }),
    ("select", {
        $0.line([(9, 4), (15, 4)]); $0.line([(9, 20), (15, 20)]); $0.line([(12, 4), (12, 20)])
    }),
]

// MARK: The font file

struct Bytes {
    var data = Data()
    mutating func u16(_ v: Int) { data.append(contentsOf: [UInt8(truncatingIfNeeded: v >> 8), UInt8(truncatingIfNeeded: v)]) }
    mutating func u32(_ v: Int) { u16(v >> 16); u16(v) }
    mutating func pad() { while data.count % 4 != 0 { data.append(0) } }
}
func table(_ write: (inout Bytes) -> Void) -> Data {
    var bytes = Bytes()
    write(&bytes)
    return bytes.data
}

let em = 960
let first = 0xE900
// Glyph 0 is .notdef, left empty.
let glyphs = [[]] + icons.map { icon -> [[(Int, Int)]] in
    let pen = Pen()
    icon.1(pen)
    return pen.contours()
}
let count = glyphs.count

func bounds(_ glyph: [[(Int, Int)]]) -> (Int, Int, Int, Int) {
    let points = glyph.flatMap { $0 }
    guard !points.isEmpty else { return (0, 0, 0, 0) }
    let (xs, ys) = (points.map(\.0), points.map(\.1))
    return (xs.min()!, ys.min()!, xs.max()!, ys.max()!)
}

var glyf = Bytes()
var offsets = [0]
for glyph in glyphs {
    if !glyph.isEmpty {
        let box = bounds(glyph)
        glyf.u16(glyph.count)
        for v in [box.0, box.1, box.2, box.3] { glyf.u16(v) }
        var end = -1
        for contour in glyph { end += contour.count; glyf.u16(end) }
        glyf.u16(0)  // no hinting
        let points = glyph.flatMap { $0 }
        glyf.data.append(contentsOf: points.map { _ in UInt8(1) })  // on the curve, 16-bit deltas
        for axis in [\(Int, Int).0, \(Int, Int).1] {
            var last = 0
            for point in points { glyf.u16(point[keyPath: axis] - last); last = point[keyPath: axis] }
        }
        glyf.pad()
    }
    offsets.append(glyf.data.count)
}
let all = bounds(glyphs.flatMap { $0 })

let name = table { t in
    let names = [(1, "grammi icons"), (2, "Regular"), (3, "grammi icons"), (4, "grammi icons"), (6, "grammi-icons")]
    let texts = names.map { $0.1.data(using: .utf16BigEndian)! }
    for v in [0, names.count, 6 + 12 * names.count] { t.u16(v) }
    var offset = 0
    for (name, text) in zip(names, texts) {
        for v in [3, 1, 0x409, name.0, text.count, offset] { t.u16(v) }
        offset += text.count
    }
    for text in texts { t.data.append(text) }
}
let tables: [(String, Data)] = [
    ("OS/2", table { t in
        for v in [4, em, 400, 5, 0] { t.u16(v) }
        for _ in 0..<11 { t.u16(0) }  // sub- and superscript, strikeout, family class
        for _ in 0..<5 { t.u16(0) }  // panose
        for v in [0, 1 << 28, 0, 0] { t.u32(v) }  // private use area
        t.data.append("GRMI".data(using: .ascii)!)
        for v in [0x40, first, first + count - 2, em, 0, 0, em, 0] { t.u16(v) }
        for v in [1, 0] { t.u32(v) }
        for v in [0, 0, 0, 32, 0] { t.u16(v) }
    }),
    ("cmap", table { t in
        for v in [0, 1, 3, 1] { t.u16(v) }
        t.u32(12)
        // Format 4: one segment for the icons, one that ends the table.
        for v in [4, 32, 0, 4, 4, 1, 0] { t.u16(v) }
        for v in [first + count - 2, 0xFFFF, 0, first, 0xFFFF, 1 - first, 1, 0, 0] { t.u16(v) }
    }),
    ("glyf", glyf.data),
    ("head", table { t in
        for v in [0x10000, 0x10000, 0, 0x5F0F_3CF5] { t.u32(v) }
        for v in [3, em] { t.u16(v) }
        for _ in 0..<4 { t.u32(0) }  // no dates, so the same icons give the same file
        for v in [all.0, all.1, all.2, all.3, 0, 8, 2, 1, 0] { t.u16(v) }
    }),
    ("hhea", table { t in
        t.u32(0x10000)
        // The em box is the line box, so an icon of size s fills s×s.
        for v in [em, 0, 0, em, 0, 0, em, 1, 0, 0, 0, 0, 0, 0, 0, count] { t.u16(v) }
    }),
    ("hmtx", table { t in for glyph in glyphs { t.u16(em); t.u16(bounds(glyph).0) } }),
    ("loca", table { t in for offset in offsets { t.u32(offset) } }),
    ("maxp", table { t in
        t.u32(0x10000)
        let points = glyphs.map { $0.reduce(0) { $0 + $1.count } }.max()!
        for v in [count, points, glyphs.map(\.count).max()!, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0] { t.u16(v) }
    }),
    ("name", name),
    ("post", table { t in for v in [0x30000, 0, 0, 1, 0, 0, 0, 0] { t.u32(v) } }),
]

func checksum(_ data: Data) -> Int {
    var padded = Bytes(data: data)
    padded.pad()
    let bytes = [UInt8](padded.data)
    return stride(from: 0, to: bytes.count, by: 4).reduce(0) { sum, i in
        (sum + bytes[i..<i + 4].reduce(0) { $0 << 8 | Int($1) }) & 0xFFFF_FFFF
    }
}

var font = Bytes()
let power = Int(log2(Double(tables.count)))
font.u32(0x10000)
for v in [tables.count, 16 << power, power, 16 * (tables.count - (1 << power))] { font.u16(v) }
var offset = 12 + 16 * tables.count
var head = 0
for (tag, data) in tables {
    if tag == "head" { head = offset }
    font.data.append(tag.data(using: .ascii)!)
    for v in [checksum(data), offset, data.count] { font.u32(v) }
    offset += (data.count + 3) / 4 * 4
}
for (_, data) in tables { font.data.append(data); font.pad() }
var adjustment = Bytes()
adjustment.u32((0xB1B0_AFBA - checksum(font.data)) & 0xFFFF_FFFF)
font.data.replaceSubrange(head + 8..<head + 12, with: adjustment.data)

try font.data.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
print("\(icons.count) icons, \(font.data.count) bytes")
