use std::process::Command;

fn lints(text: &str) -> Vec<harper_json::Value> {
    let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .args(["--no-color", "lint", "--format", "json", text])
        .output()
        .unwrap();
    assert!(
        output.status.code() != Some(101),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let results: harper_json::Value = harper_json::from_slice(&output.stdout).unwrap();
    results[0]["lints"].as_array().unwrap().clone()
}

#[test]
fn technical_words_and_names_keep_their_written_form() {
    for (text, rule) in [
        ("This is an x64 processor.", "AnA"),
        ("This is a SHA-256 hash.", "AnA"),
        ("The program prints its SHA-256.", "ItsContraction"),
        ("Chance A is available.", "AnA"),
        ("INP is a metric.", "WrongNegative"),
        ("Node.js is available.", "SpellCheck"),
        ("Node.js is available.", "OrthographicConsistency"),
        ("Cai and Gao wrote the paper.", "OrthographicConsistency"),
    ] {
        assert!(
            lints(text)
                .iter()
                .all(|lint| lint["rule"].as_str() != Some(rule)),
            "{text}: {rule}"
        );
    }
}

#[test]
fn your_the_best_prefers_youre_the_best() {
    let found = lints("Your the best person for the job.");
    let lint = found.iter().find(|lint| lint["rule"] == "TheMy").unwrap();
    assert_eq!(
        lint["suggestions"][0].as_str(),
        Some("Replace with: “You're the”")
    );
}

#[test]
fn planted_grammar_mistakes_are_reported() {
    let mut missing = Vec::new();
    for (text, rule) in [
        ("The list of items are on the table.", "ListOfAre"),
        ("Yesterday I go to the market.", "YesterdayIGo"),
        ("I have less friends than you.", "LessFriends"),
        ("Me and him went to the park.", "MeAndHimWent"),
        ("I seen that movie last week.", "ISeen"),
        ("There is many reasons to stay.", "ThereIsMany"),
        ("Please loose the attitude.", "LooseTheAttitude"),
    ] {
        if lints(text)
            .iter()
            .all(|lint| lint["rule"].as_str() != Some(rule))
        {
            missing.push(format!("{text}: no {rule} finding"));
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn nearby_correct_sentences_stay_clear_of_the_new_rules() {
    let rules = [
        "ListOfAre",
        "YesterdayIGo",
        "LessFriends",
        "MeAndHimWent",
        "ISeen",
        "ThereIsMany",
        "LooseTheAttitude",
    ];
    for text in [
        "The list of items is on the table.",
        "Yesterday I went to the market.",
        "I have fewer friends than you.",
        "He and I went to the park.",
        "I saw that movie last week.",
        "There are many reasons to stay.",
        "Please lose the attitude.",
        "There is many a reason to stay.",
        "They saw me and him at the park.",
    ] {
        assert!(
            lints(text)
                .iter()
                .all(|lint| !rules.contains(&lint["rule"].as_str().unwrap())),
            "{text}"
        );
    }
}
