// pry · © 2026 Jay · https://github.com/ag0nyy-ops/pry · MIT, see LICENSE
import Foundation

/// Cheap syntax shading: comments, strings, numbers, keywords and config keys,
/// found with one regular expression. No parsing, no error checking.
public struct Highlight: Sendable {
    public enum Shade: Equatable, Sendable { case comment, string, number, keyword, key }

    public let name: String
    private let pattern: String
    private let shades: [Shade]

    private static let strings = #""(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'"#
    private static let number = #"\b(?:0x[0-9a-fA-F_]+|\d[\d_]*(?:\.\d+)?)\b"#
    private static let words = "as async await break case catch class const continue def default defer do elif else enum export extends false final fn for from func function go guard if impl import in interface is let local match mod mut namespace new nil none null package private pub public return self static struct super switch then this throw trait true try type typeof use var void where while with yield None True False"

    private static var keywords: String { #"\b(?:"# + words.split(separator: " ").joined(separator: "|") + #")\b"# }

    private init(_ name: String, _ parts: [(Shade, String)]) {
        self.name = name
        pattern = parts.map { "(\($0.1))" }.joined(separator: "|")
        shades = parts.map(\.0)
    }

    /// Picks the style from the file's name: dotfiles have no extension to go by.
    public static func forFile(_ fileName: String) -> Highlight? {
        let name = fileName.lowercased()
        let ext = (name as NSString).pathExtension
        let slash = #"//[^\n]*|/\*(?:[^*]|\*(?!/))*\*/"#
        let hash = #"(?<![^\s])#[^\n]*"#
        let code = { (label: String, comment: String) in
            Highlight(label, [(.comment, comment), (.string, strings), (.number, number), (.keyword, keywords)])
        }
        let config = { (label: String, comment: String) in
            Highlight(label, [(.comment, comment), (.key, #"(?m:^)[ \t]*(?:export[ \t]+)?[A-Za-z0-9_.\-]+(?=[ \t]*[=:])"#),
                              (.string, strings), (.number, number)])
        }
        if name == ".env" || name.hasPrefix(".env.") || ext == "env" { return config("env", #"(?m:^)[ \t]*#[^\n]*"#) }
        if [".gitignore", ".dockerignore", ".gitattributes", ".gitconfig", ".npmrc", ".editorconfig"].contains(name)
            || ["ini", "cfg", "conf", "properties", "toml", "yaml", "yml"].contains(ext) {
            return config("config", #"(?m:^)[ \t]*[#;][^\n]*"#)
        }
        if [".bashrc", ".bash_profile", ".profile", ".zshrc", ".zprofile", ".zshenv", "dockerfile", "makefile", "gemfile", "rakefile", "podfile", "brewfile"].contains(name)
            || ["sh", "bash", "zsh", "py", "rb", "r", "pl", "ps1", "cmake"].contains(ext) {
            return code("script", hash)
        }
        if ["swift", "rs", "c", "h", "cpp", "cc", "hpp", "m", "mm", "java", "kt", "go", "js", "mjs", "cjs", "jsx", "ts", "tsx", "cs", "php", "dart", "zig", "scss", "css", "jsonc", "gradle"].contains(ext) {
            return code("code", slash)
        }
        if ["json", "jsonl"].contains(ext) {
            return Highlight("json", [(.key, #""(?:\\.|[^"\\\n])*"(?=\s*:)"#), (.string, strings), (.number, number), (.keyword, #"\b(?:true|false|null)\b"#)])
        }
        if ["html", "htm", "xml", "svg", "plist", "vue", "svelte"].contains(ext) {
            return Highlight("markup", [(.comment, #"<!--(?:[^-]|-(?!->))*-->"#), (.string, strings), (.keyword, #"</?[A-Za-z][A-Za-z0-9:\-]*|/?>"#)])
        }
        if ["lua", "sql"].contains(ext) { return code("script", #"--[^\n]*"#) }
        return nil
    }

    public func spans(_ text: String) -> [(range: NSRange, shade: Shade)] {
        guard let re = try? NSRegularExpression(pattern: pattern) else { return [] }
        var out: [(range: NSRange, shade: Shade)] = []
        // A run of unclosed comments or quotes makes the pattern rescan the rest from each one:
        // minutes on 300 KB, on the main thread, with unsaved edits behind it.
        // ponytail: stops shading there. A hand-written scanner if real files ever hit it.
        let deadline = Date().addingTimeInterval(0.5)
        re.enumerateMatches(in: text, options: .reportProgress, range: NSRange(location: 0, length: (text as NSString).length)) { m, _, stop in
            if Date() > deadline { stop.pointee = true }
            guard let m else { return }
            for (i, shade) in shades.enumerated() where m.range(at: i + 1).location != NSNotFound {
                out.append((m.range(at: i + 1), shade))
                break
            }
        }
        return out
    }
}
