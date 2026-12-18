//! .cs の本文から、注意する書き方（外部プログラムの起動・通信・ファイルの削除・Unity を開いただけで動く処理など）を、
//! 行ごとに探す。決まった書き方を探すだけで、見つからなくても安全とは限らない。
//!
//! 前処理でコメントを空白にし（改行は残すので、行番号は変わらない）、文字列の中身は残す（`"cmd.exe"` を拾うため）。

use std::sync::LazyLock;

use regex::Regex;

use crate::preview::decode_text;

/// これより大きいファイルは読まない（調べていないことにする）
pub const SCAN_LIMIT: u64 = 4 * 1024 * 1024;
/// 1ファイルで出す件数の上限。超えたら [`FileScan::more`]
pub const MAX_HITS: usize = 200;
/// 当たった行の本文の長さ（文字数）
pub const TEXT_CHARS: usize = 160;

/// 注意する書き方の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Process,
    Network,
    Delete,
    Autorun,
    Registry,
    Native,
    LoadCode,
    Base64,
}

impl Rule {
    /// 表の順（同じ行の中の並び）
    pub const ALL: [Rule; 8] = [
        Rule::Process,
        Rule::Network,
        Rule::Delete,
        Rule::Autorun,
        Rule::Registry,
        Rule::Native,
        Rule::LoadCode,
        Rule::Base64,
    ];

    /// 画面に渡す文字列（ラベルは画面が持つ）
    pub fn key(self) -> &'static str {
        match self {
            Rule::Process => "process",
            Rule::Network => "network",
            Rule::Delete => "delete",
            Rule::Autorun => "autorun",
            Rule::Registry => "registry",
            Rule::Native => "native",
            Rule::LoadCode => "loadCode",
            Rule::Base64 => "base64",
        }
    }

    fn pattern(self) -> &'static str {
        match self {
            Rule::Process => {
                r#"\bProcess\s*\.\s*Start\b|\bProcessStartInfo\b|\bSystem\s*\.\s*Diagnostics\s*\.\s*Process\b|(?i:\b(?:cmd|powershell|pwsh|mshta|rundll32|regsvr32|wscript|cscript)\.exe\b|"\s*(?:cmd|powershell|pwsh|mshta|rundll32|regsvr32|wscript|cscript)\s*")"#
            }
            Rule::Network => {
                r"\b(?:UnityWebRequest|HttpClient|WebClient|HttpWebRequest|TcpClient|UdpClient|ClientWebSocket)\b|\bWebRequest\s*\.\s*Create\b|\bnew\s+Socket\b"
            }
            Rule::Delete => {
                r"\bFile\s*\.\s*Delete\b|\bDirectory\s*\.\s*Delete\b|\bFileUtil\s*\.\s*Delete\w*"
            }
            Rule::Autorun => {
                r"\b(?:InitializeOnLoad|InitializeOnLoadMethod|DidReloadScripts|AssetPostprocessor)\b"
            }
            Rule::Registry => r"\bRegistry\s*\.|\bRegistryKey\b",
            Rule::Native => r"\b(?:DllImport|LibraryImport|GetDelegateForFunctionPointer)\b",
            Rule::LoadCode => {
                r"\bAssembly\s*\.\s*(?:Load|LoadFrom|LoadFile|UnsafeLoadFrom)\b|\bCSharpCodeProvider\b|\bCompileAssemblyFromSource\b"
            }
            Rule::Base64 => r"\bFromBase64String\b",
        }
    }
}

static REGEXES: LazyLock<Vec<(Rule, Regex)>> = LazyLock::new(|| {
    Rule::ALL
        .iter()
        .map(|&r| (r, Regex::new(r.pattern()).expect("規則の正規表現")))
        .collect()
});

/// 当たった1行
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// 1から数える
    pub line: u32,
    pub rule: Rule,
    /// 元の行を trim して、[`TEXT_CHARS`] 文字まで
    pub text: String,
}

/// 1ファイルの結果
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileScan {
    pub hits: Vec<Hit>,
    /// [`MAX_HITS`] を超えて、残りを出していない
    pub more: bool,
}

/// コメントを空白に置き換える（改行は残す）。文字列・文字の中身は残す
fn strip_comments(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let blank = |ch: char| if ch == '\n' || ch == '\r' { ch } else { ' ' };
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        match ch {
            '/' if c.get(i + 1) == Some(&'/') => {
                while i < c.len() && c[i] != '\n' && c[i] != '\r' {
                    out.push(' ');
                    i += 1;
                }
            }
            '/' if c.get(i + 1) == Some(&'*') => {
                out.push_str("  ");
                i += 2;
                while i < c.len() {
                    if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                        out.push_str("  ");
                        i += 2;
                        break;
                    }
                    out.push(blank(c[i]));
                    i += 1;
                }
            }
            '"' => {
                // 直前の `$` `@` で、文字列の種類が決まる
                let mut verbatim = false;
                let mut k = out.chars().rev().take(2);
                for p in [k.next(), k.next()] {
                    match p {
                        Some('@') => verbatim = true,
                        Some('$') => {}
                        _ => break,
                    }
                }
                let quotes = c[i..].iter().take_while(|&&x| x == '"').count();
                if quotes >= 3 {
                    // 生文字列：同じ数以上の `"` で閉じる
                    out.extend(std::iter::repeat_n('"', quotes));
                    i += quotes;
                    while i < c.len() {
                        let run = c[i..].iter().take_while(|&&x| x == '"').count();
                        if run >= quotes {
                            out.extend(std::iter::repeat_n('"', run));
                            i += run;
                            break;
                        }
                        out.push(c[i]);
                        i += 1;
                    }
                } else {
                    out.push('"');
                    i += 1;
                    while i < c.len() {
                        let x = c[i];
                        if verbatim {
                            if x == '"' {
                                if c.get(i + 1) == Some(&'"') {
                                    out.push_str("\"\"");
                                    i += 2;
                                    continue;
                                }
                                out.push('"');
                                i += 1;
                                break;
                            }
                        } else if x == '\\' && i + 1 < c.len() && c[i + 1] != '\n' {
                            out.push(x);
                            out.push(c[i + 1]);
                            i += 2;
                            continue;
                        } else if x == '"' {
                            out.push('"');
                            i += 1;
                            break;
                        } else if x == '\n' {
                            // 閉じていない文字列は行で終える
                            break;
                        }
                        out.push(x);
                        i += 1;
                    }
                }
            }
            '\'' => {
                // 文字リテラル（`'"'`・`'\''`）。形が合わなければ `'` だけ出して進む
                let end = match (c.get(i + 1), c.get(i + 2)) {
                    (Some('\\'), Some(_)) => c[i + 3..]
                        .iter()
                        .take(8)
                        .position(|&x| x == '\'')
                        .map(|p| i + 3 + p),
                    (Some(x), Some('\'')) if *x != '\'' && *x != '\n' => Some(i + 2),
                    _ => None,
                };
                match end {
                    Some(e) => {
                        out.extend(&c[i..=e]);
                        i = e + 1;
                    }
                    None => {
                        out.push('\'');
                        i += 1;
                    }
                }
            }
            _ => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

/// .cs の本文を調べる。行の並び、同じ行の中では [`Rule::ALL`] の順。同じ行・同じ規則は1件
pub fn scan_cs(text: &str) -> FileScan {
    let cleaned = strip_comments(text);
    let mut scan = FileScan::default();
    for (n, (orig, line)) in text.split('\n').zip(cleaned.split('\n')).enumerate() {
        for (rule, re) in REGEXES.iter() {
            if !re.is_match(line) {
                continue;
            }
            if scan.hits.len() >= MAX_HITS {
                scan.more = true;
                return scan;
            }
            scan.hits.push(Hit {
                line: u32::try_from(n + 1).unwrap_or(u32::MAX),
                rule: *rule,
                text: orig
                    .trim_end_matches('\r')
                    .trim()
                    .chars()
                    .take(TEXT_CHARS)
                    .collect(),
            });
        }
    }
    scan
}

/// バイト列を文字に直して（プレビューと同じ [`decode_text`]）調べる。テキストとして読めなければ None
pub fn scan_bytes(bytes: &[u8]) -> Option<FileScan> {
    decode_text(bytes, false).map(|t| scan_cs(&t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(src: &str) -> Vec<(u32, &'static str)> {
        scan_cs(src)
            .hits
            .iter()
            .map(|h| (h.line, h.rule.key()))
            .collect()
    }

    #[test]
    fn 各規則に当たる() {
        let cases: [(&str, &str); 14] = [
            ("Process . Start(x);", "process"),
            ("new ProcessStartInfo(\"a\")", "process"),
            ("var p = \"cmd.exe\";", "process"),
            ("Run(\"powershell\");", "process"),
            ("new UnityWebRequest(url)", "network"),
            ("new  Socket(a,b,c)", "network"),
            ("WebRequest.Create(u)", "network"),
            ("File.Delete(p);", "delete"),
            ("FileUtil.DeleteFileOrDirectory(p);", "delete"),
            ("[InitializeOnLoad]", "autorun"),
            ("Registry.CurrentUser", "registry"),
            ("[DllImport(\"user32\")]", "native"),
            ("Assembly.LoadFrom(p)", "loadCode"),
            ("Convert.FromBase64String(s)", "base64"),
        ];
        for (src, key) in cases {
            assert_eq!(rules(src), vec![(1, key)], "{src}");
        }
        assert!(rules("var cmd = 1; Debug.Log(cmd);").is_empty());
        assert!(rules("class A { void Update() {} }").is_empty());
    }

    #[test]
    fn コメントの中は拾わない() {
        let src = "// File.Delete(a);\n/* Process.Start(b);\n  HttpClient c; */\nint x; /* x */ File.Delete(z);\n";
        assert_eq!(rules(src), vec![(4, "delete")]);
    }

    #[test]
    fn 文字列の中のスラッシュで後ろが消えない() {
        let src = "var u = \"http://x\"; File.Delete(u);";
        assert_eq!(rules(src), vec![(1, "delete")]);
        // 文字列の中身は残る
        assert_eq!(rules("var s = \"cmd.exe\"; // x"), vec![(1, "process")]);
    }

    #[test]
    fn 逐語的文字列と文字リテラルで崩れない() {
        // `""` は文字列の続き。その後ろの // はコメント
        let src = "var a = @\"a\"\"b // File.Delete\"; Registry.X; // Process.Start\n";
        assert_eq!(rules(src), vec![(1, "delete"), (1, "registry")]);
        // 文字 `"` が文字列の始まりにならない
        let src = "var q = '\"'; File.Delete(p);\nHttpClient c;";
        assert_eq!(rules(src), vec![(1, "delete"), (2, "network")]);
        let src = "var q = '\\''; File.Delete(p);";
        assert_eq!(rules(src), vec![(1, "delete")]);
        // 補間・生文字列
        assert_eq!(
            rules("var s = $@\"{a}\"\"//\"; File.Delete(p);"),
            vec![(1, "delete")]
        );
        assert_eq!(
            rules("var s = \"\"\"\n // x \"\"\"; Registry.Y;"),
            vec![(2, "registry")]
        );
    }

    #[test]
    fn 複数行のコメントで行番号がずれない() {
        let src = "a\r\n/*\r\n\r\n*/\r\nFile.Delete(p);   \r\n";
        let s = scan_cs(src);
        assert_eq!(s.hits.len(), 1);
        assert_eq!(s.hits[0].line, 5);
        assert_eq!(s.hits[0].text, "File.Delete(p);");
    }

    #[test]
    fn 同じ行の同じ規則は1件で_並びは行と表の順() {
        let src =
            "File.Delete(a); Directory.Delete(b);\nConvert.FromBase64String(x); Process.Start(y);";
        assert_eq!(
            rules(src),
            vec![(1, "delete"), (2, "process"), (2, "base64")]
        );
    }

    #[test]
    fn 二百件を超えたら_more() {
        let src = "File.Delete(a);\n".repeat(MAX_HITS);
        let s = scan_cs(&src);
        assert_eq!((s.hits.len(), s.more), (MAX_HITS, false));
        let src = "File.Delete(a);\n".repeat(MAX_HITS + 5);
        let s = scan_cs(&src);
        assert_eq!((s.hits.len(), s.more), (MAX_HITS, true));
    }

    #[test]
    fn 行の本文は160文字まで() {
        let long = format!("File.Delete(\"{}\");", "あ".repeat(300));
        let s = scan_cs(&long);
        assert_eq!(s.hits[0].text.chars().count(), TEXT_CHARS);
    }

    #[test]
    fn バイナリは調べない() {
        assert!(scan_bytes(b"MZ\0\0\0\0").is_none());
        assert_eq!(scan_bytes(b"File.Delete(a);").unwrap().hits.len(), 1);
    }
}
