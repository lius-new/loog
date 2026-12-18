import Foundation

struct ReportRow: Codable, Hashable {
    let region: String
    let category: Category
    let units: Int

    enum Category: String, Codable, CaseIterable { case received, shipped, returned }
}

protocol ReportWriter {
    associatedtype Output
    func render(_ rows: [ReportRow]) throws -> Output
}

struct RegionSummary: Codable {
    let region: String
    var quantities: [ReportRow.Category: Int]
    var total: Int { quantities.values.reduce(0, +) }
}

extension Sequence where Element == ReportRow {
    func summaries() -> [RegionSummary] {
        Dictionary(grouping: self, by: \.region).map { key, group in
            let totals = group.reduce(into: [ReportRow.Category: Int]()) { summary, row in
                summary[row.category, default: 0] += row.units
            }
            return RegionSummary(region: key, quantities: totals)
        }.sorted { $0.region < $1.region }
    }
}

struct JSONReport: ReportWriter {
    func render(_ rows: [ReportRow]) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        return try encoder.encode(rows.summaries())
    }
}

struct MarkdownReport: ReportWriter {
    func render(_ rows: [ReportRow]) throws -> String {
        var output = "| Region | Received | Shipped | Returned |\n|---|---:|---:|---:|\n"
        for summary in rows.summaries() {
            output.append("| \(summary.region) |")
            for category in ReportRow.Category.allCases {
                output.append(" \(summary.quantities[category, default: 0]) |")
            }
            output.append("\n")
        }
        return output
    }
}

func writeReport<W: ReportWriter>(rows: [ReportRow], using writer: W) throws -> W.Output {
    try writer.render(rows)
}

let input = #"""
[
  {"region":"North","category":"shipped","units":17},
  {"region":"West","category":"returned","units":2},
  {"region":"North","category":"received","units":9}
]
"""#

do {
    let data = Data(input.utf8)
    let rows = try JSONDecoder().decode([ReportRow].self, from: data)
    let markdown = try writeReport(rows: rows, using: MarkdownReport())
    print(markdown)
} catch {
    FileHandle.standardError.write(Data("Unable to render report: \(error)\n".utf8))
}
