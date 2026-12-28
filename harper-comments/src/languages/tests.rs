use std::collections::BTreeSet;

use super::language;

const LANGUAGES: [&str; 34] = [
    "c",
    "clojure",
    "cmake",
    "cpp",
    "csharp",
    "daml",
    "dart",
    "elixir",
    "gleam",
    "go",
    "groovy",
    "haskell",
    "hcl",
    "java",
    "javascript",
    "javascriptreact",
    "kotlin",
    "lua",
    "nix",
    "php",
    "powershell",
    "r",
    "ruby",
    "rust",
    "scala",
    "shellscript",
    "solidity",
    "swift",
    "terraform",
    "terraform-vars",
    "toml",
    "typescript",
    "typescriptreact",
    "zig",
];

fn found(id: &str, source: &str) -> (Vec<String>, Vec<String>) {
    let source: Vec<char> = source.chars().collect();
    let found = language(id).unwrap().read(&source);
    let texts = |places: Vec<std::ops::Range<usize>>| {
        let texts = places.into_iter();
        texts.map(|place| source[place].iter().collect()).collect()
    };
    (texts(found.comments), texts(found.names))
}

/// The files have comments with the words `c1`, `c2` and so on, and the word `no` in strings and
/// code that look like comments.
#[test]
fn finds_all_comments_and_nothing_else() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/comment_sources");
    let mut count = 0;
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let id = path.file_stem().unwrap().to_str().unwrap().to_owned();
        let source = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        let is_number = |word: &&str| {
            word.strip_prefix('c')
                .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
        };
        let words = |text: &str| -> BTreeSet<String> {
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|word| is_number(word) || *word == "no")
                .map(str::to_owned)
                .collect()
        };

        let mut wanted = words(&source);
        wanted.remove("no");
        assert!(wanted.len() > 3, "{id}");
        assert_eq!(words(&found(&id, &source).0.join("\n")), wanted, "{id}");
        count += 1;
    }
    assert!(count > 25);
}

#[test]
fn finds_the_names() {
    let names = |id: &str, source: &str| found(id, source).1;
    assert_eq!(
        names(
            "rust",
            "pub fn áb<'a>(r#type: &'a Foo) { x1.y::<u8>(0x1f, 1.5e3) }"
        ),
        ["áb", "a", "r#type", "a", "Foo", "x1", "y"]
    );
    assert_eq!(
        names("typescript", "const $a = this.b_c / \"no\".d // no"),
        ["$a", "b_c", "d"]
    );
    assert_eq!(
        names("javascriptreact", "return <a.b c-d={e}>no {f} no</a.b>"),
        ["a", "b", "c-d", "e", "f", "a", "b"]
    );
    assert_eq!(names("nix", "a-b' = c.d;"), ["a-b'", "c", "d"]);
    assert_eq!(
        names("ruby", "class A; def b?(c) = @d + :e + c"),
        ["b?", "c", "c"]
    );
    assert_eq!(
        names("cmake", "if(A)\nfind_package(B c)\nendif()"),
        ["find_package"]
    );
    assert_eq!(
        names("powershell", "Get-A [System.IO.File] $b"),
        ["System", "IO", "File"]
    );
    assert!(names("shellscript", "a=b; c $d").is_empty());
}

#[test]
fn reads_code_that_is_being_written() {
    let comments = |id: &str, source: &str| found(id, source).0;
    // A quote without an end is no string.
    assert_eq!(comments("rust", "let a = \"b; // c\nd"), ["// c"]);
    assert_eq!(comments("java", "it's // a\n' // b"), ["// a", "// b"]);
}

#[test]
fn finds_comments_in_odd_places() {
    let comments = |id: &str, source: &str| found(id, source).0;
    assert_eq!(
        comments("javascript", "a-->b\n --> c\n<!-- d"),
        ["--> c", "<!-- d"]
    );
    assert_eq!(comments("php", "a // b"), Vec::<String>::new());
    assert_eq!(comments("shellscript", "\u{feff}# a"), ["# a"]);
    assert_eq!(comments("rust", "/* a"), ["/* a"]);
    assert_eq!(
        comments("lua", "--[==[ a ]=] ]==] b --[ c"),
        ["--[==[ a ]=] ]==]", "--[ c"]
    );
}

#[test]
fn a_slash_divides_or_starts_a_regular_expression() {
    for start in [
        "if (a) ",
        "if (f(a) && (b)) ",
        "while(a)",
        "for (const a of b)\n ",
        "for await (const a of b) ",
        "with (a) ",
        "if (a) {}\n",
        "function f() {}\n",
        "x = ",
        "x++;",
        "return ",
        "if /* a */ (b) ",
        "{} // a\n",
        "{ {} }\n",
        "() => {}\n",
        "try {} finally {}\n",
        "if (a) {} else {}\n",
        "a: {}\n",
        "{ a: {} }\n",
        "class A { b() {} }\n",
        "b ? c : d; a: {}\n",
        "f(function () {}, {}, `${{}}`, a?.b, a ?? b); a: {}\n",
        "`${() => {}}`;",
        "f({ a: (b }); {}\n",
        "f(...a, ...typeof ",
        "for (const a of ",
        "for (;;) {}\n",
        "for (a;; {}) {}\n",
        "a\n!",
        "a // b\n! ",
        "a /*\n*/ !",
        "if (a) !",
        "f(1., ",
    ] {
        for id in ["javascript", "javascriptreact", "typescript"] {
            let source = format!("{start}/[//]b/.test(c); // d");
            let comments = found(id, &source).0;
            assert_eq!(comments.last().unwrap(), "// d", "{source}");
            assert!(!comments.iter().any(|text| text.contains(']')), "{source}");
        }
    }
    // The cases of a `switch` have their own blocks.
    for label in ["case a", "default", "case a ? b : c", "case a?b:c"] {
        let source = format!("switch (a) {{ {label}: {{}}\n/[//]b/.test(c); // d\n}}");
        assert_eq!(found("typescript", &source).0, ["// d"], "{source}");
    }
    for start in [
        "a!",
        "f(a)!",
        "a !",
        "f(a)\t! !",
        "a /* b */ !",
        "{} !",
        "type",
        "a as const",
        "a?.[b]!",
    ] {
        let source = format!("b = {start} / c!; // d / e");
        let comments = found("typescript", &source).0;
        assert_eq!(comments.last().unwrap(), "// d / e", "{source}");
    }
    for start in [
        "f(a)",
        "a.if(b)",
        "(a)",
        "a[b]",
        "a++",
        "a--",
        "$while(b)",
        "if (a) (b)",
        "a = {}",
        "a = { b: {} }",
        "a = [{}]",
        "a = b ? {} : {}",
        "a = b?{}:{}",
        "a = b?.5:{}",
        "a = (b, {})",
        "return {}",
        "return /* a */ {}",
        "a = /* b */ {}",
        "a.default",
        "a?.return",
        "a.of",
        "a . default",
        "a.\n    default",
        "a. /* b */ default",
        "a. if (b)",
        "1.",
        "1.5",
        "[1., 2.]",
        "of",
        "for (a; {}",
        "for (a; b; {}",
        "undefined",
        "a = { b() {}, c: {} }",
        "a = { b: () => {}, c: {} }",
    ] {
        let source = format!("{start} / 2; // c / d");
        let comments = found("javascript", &source).0;
        assert_eq!(comments.last().unwrap(), "// c / d", "{source}");
    }
    let source = "a = `${{} / 2 / b}`; // c";
    assert_eq!(found("javascript", source).0, ["// c"]);
    assert_eq!(found("groovy", "a++ / 2 // c / d").0, ["// c / d"]);
    assert_eq!(found("groovy", "a.class / 2 // c / d").0, ["// c / d"]);
}

#[test]
fn a_shell_can_end_a_text_with_any_word() {
    for (start, end) in [
        ("<<123", "123"),
        ("<<\\EOF", "EOF"),
        ("<< \\E\\OF", "EOF"),
        ("<<E'O'\"F\"", "EOF"),
        ("<<EOF.txt", "EOF.txt"),
        ("<<-'a b'", "\ta b"),
        ("<<''", ""),
        ("<<!", "!"),
        ("<<EOF;", "EOF"),
        ("$((1 + 2)) <<EOF", "EOF"),
        ("a[1] <<EOF", "EOF"),
        ("'a[b' <<EOF", "EOF"),
        ("\"((\" <<EOF", "EOF"),
        ("a[b <<EOF", "EOF"),
        ("a['b]' <<EOF", "EOF"),
        ("\\( \\[ <<EOF", "EOF"),
        ("; ((a); b) <<EOF", "EOF"),
        ("${a[\"b]\"]} <<EOF", "EOF"),
    ] {
        let source = format!("cat {start} # a\n# no\n{end}\n# b");
        assert_eq!(found("shellscript", &source).0, ["# a", "# b"], "{source}");
    }
    for start in [
        "echo 'a[b'",
        "echo '(('",
        "echo a[b",
        "echo # ((",
        "cat <<A\n((\nA",
        "f() { ((a++)); }",
        "a[1 << 2]=3",
    ] {
        let source = format!("{start}\ncat <<EOF\n# no\nEOF\n# b");
        let comments = found("shellscript", &source).0;
        assert_eq!(comments.last().unwrap(), "# b", "{source}");
        assert!(!comments.contains(&"# no".to_owned()), "{source}");
    }
    // A command in arithmetic can have a text, and one in a string arithmetic.
    let source = "a=$(( $(cat <<EOF\n# no\nEOF\n) << 2 )) # a\n\"$((1 << 2))\" # b\n2\n";
    assert_eq!(found("shellscript", source).0, ["# a", "# b"]);
    for source in [
        "((a = 1 << 2)) # a\n# b\n2\n",
        "a=$(((1 + 2) << 3)) # a\n# b\n3\n",
        "a=$((1 +\n (2) << 3)) # a\n# b\n3\n",
        "a[1 << 2]=3 # a\n# b\n2\n",
        "a=$[1 << 2] # a\n# b\n2\n",
        "a[b[1] << 2]=3 # a\n# b\n2\n",
        "((a[1] << 2)) # a\n# b\n2\n",
        "a << # a\n# b\n",
    ] {
        assert_eq!(found("shellscript", source).0, ["# a", "# b"], "{source}");
    }
}

/// The time is not measured, but with time that grows with the square of the length, this would
/// take minutes.
#[test]
fn long_ends_that_are_missing_take_no_time() {
    let count = 200_000;
    let marks = |mark: &str, count: usize| mark.repeat(count);
    let (quotes, hashes, name) = (marks("\"", count), marks("#", count), marks("a", count));
    for (id, source) in [
        (
            "csharp",
            format!("{quotes} {}", marks(&(marks("\"", count / 2) + " "), 2)),
        ),
        ("rust", format!("r{hashes}\"\"{}", hashes.repeat(2))),
        ("rust", format!("r{hashes}\"{}", marks("\"###", count))),
        (
            "cpp",
            format!("R\"{name}({}", marks(&format!("){name}"), 3)),
        ),
        (
            "lua",
            format!("[{}[{}", marks("=", count), marks("]=", count)),
        ),
        ("shellscript", marks("<<a ", count)),
        ("shellscript", marks("(", count) + &marks("<<1 ", count)),
        ("shellscript", marks("a[", count)),
        (
            "shellscript",
            marks("a[b]", count) + "\n" + &marks("a[\"b\"", count),
        ),
        ("javascript", marks("if (", count) + &marks(") /", count)),
        ("javascript", marks("} /a\n", count)),
        ("javascript", marks("{", count) + &marks(")", count)),
        ("javascript", marks("a ? (", count) + &marks("]:{", count)),
        ("javascript", marks("/**/ ", count) + &marks("{ (", count)),
    ] {
        found(id, &source);
    }
    assert_eq!(
        found("csharp", "a = \"\"\"\" \"\"\" // no \"\"\"\"; // b").0,
        ["// b"]
    );
}

#[test]
fn keywords_are_in_order() {
    for id in LANGUAGES {
        if let Some(keywords) = language(id).unwrap().keywords {
            assert!(keywords.is_sorted_by(|a, b| a < b), "{id}");
        }
    }
    assert!(language("plaintext").is_none());
}

#[test]
fn hostile_code_is_read_in_a_short_time() {
    let parts = [
        "\"", "'", "`", "\"${", "`${", "\"#{", "\"\\(", "\"$(", "/", "/*", "<", "<a", "<a>",
        "<a b={", "</a", "{", "(", "\\", "\"\\\"", "#", "r#", "r#\"", "R\"(", "$/", "''", "''${",
        "<<A\n", "<<A ", "<<<A\n", "%w[", "~r/", "[a|", "[[", "[=[", "--[", "\n", "\\\n",
        "// \\\n", "?>", "<?", "-", "\"\"\"", "'''", "@\"", "$\"{", "=begin\n", "a", "1", "1.",
        "é", "/[", "a[", "a[\"$(", "((", "?", ":{", "? {", "!", "{}/",
    ];
    for id in LANGUAGES {
        for part in parts {
            for rest in ["", " ", "a", "\""] {
                let source: Vec<char> = part
                    .chars()
                    .chain(rest.chars())
                    .cycle()
                    .take(4_000)
                    .collect();
                let found = language(id).unwrap().read(&source);
                let mut end = 0;
                for place in found.comments {
                    assert!(
                        end <= place.start && place.end <= source.len(),
                        "{id} {part:?}"
                    );
                    end = place.end;
                }
            }
        }
    }
}
