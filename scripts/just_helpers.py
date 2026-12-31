"""Developer helpers for the justfile, using only Python's standard library."""

import json
import re
import string
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def annotations():
    data = json.loads((ROOT / "harper-core/annotations.json").read_text(encoding="utf-8"))
    return {**data.get("affixes", {}), **data.get("properties", {})}


def config():
    return json.loads((ROOT / "harper-core/default_config.json").read_text(encoding="utf-8"))


def format_names(names, width=120):
    lines = []
    line = "  "
    for i, name in enumerate(names):
        part = name + (", " if i + 1 < len(names) else "")
        if len(line) + len(part) > width and line != "  ":
            lines.append(line)
            line = "  "
        line += part
    lines.append(line)
    return "\n".join(lines)


def print_annotations():
    entries = annotations()
    width = max((len(flag) + 2 + len(fields.get("#", "")) for flag, fields in entries.items()), default=0)
    for flag, fields in sorted(entries.items(), key=lambda pair: pair[0].casefold()):
        description = fields.get("#", "")
        if description:
            line = f"{flag}: {description}"
            comment = fields.get("//")
            print(line + ((" " * max(1, width - len(line) + 2) + f"// {comment}") if comment else ""))
    available = lambda values: " ".join(sorted((c for c in values if c not in entries), key=str.casefold))
    print("Available letters for new flags:", available(string.ascii_letters))
    print("Available digits for new flags:", available(string.digits))
    print("Available symbols for new flags:", available(string.punctuation))
    latin = available(chr(i) for i in range(161, 256) if i != 173)
    print("Available Latin-1 characters for new flags:")
    for start in range(0, len(latin), 64):
        print("  " + latin[start:start + 64])


def suggest_annotation(value):
    entries = annotations()
    compact = "".join(value.split())
    characters = set(compact.upper() + compact.lower())
    available = sorted(characters - entries.keys())
    print(f'Checking input: "{value}"\n' + "=" * 50)
    if available:
        print(f'These characters of "{value}" are available to use for new annotations:')
        for char in available:
            print(f"  '{char}' ({ord(char)})")
        return
    movable = sorted((flag, entry) for flag, entry in entries.items() if entry.get("rename_ok") and flag in characters)
    if movable:
        print(f'None of the characters of "{value}" are available, but these annotations can be moved:')
        for flag, entry in movable:
            comment = f" ({entry['//']})" if entry.get("//") else ""
            print(f"  '{flag}': {entry.get('#', 'No description')}{comment}")
    else:
        print(f'None of the characters of "{value}" are available, and none can be moved.')


def groups():
    return [item["Group"] for item in config()["settings"] if "Group" in item]


def setting_names(group):
    names = [next(iter(item.values()))["name"] for item in group["child"]["settings"]]
    return [name for name in names if name]


def list_config(mode):
    for group in groups():
        print(f"\x1b[1m{group['label']}\x1b[0m: \x1b[36m{group['description']}\x1b[0m")
        if mode == "verbose":
            print(format_names(setting_names(group)))


def grep_config(query):
    query = query.casefold()
    for group in groups():
        if query in group["label"].casefold() or query in group["description"].casefold():
            print(f"\x1b[1m{group['label']}\x1b[0m: \x1b[36m{group['description']}\x1b[0m")


def grep_config_settings(query):
    query = query.casefold()
    for group in groups():
        found = [name for name in setting_names(group) if query in name.casefold()]
        if found:
            print(f"\x1b[1m{group['label']}\x1b[0m:")
            print(f"\x1b[36m{format_names(found)}\x1b[0m")


def sort_config_settings():
    path = ROOT / "harper-core/default_config.json"
    data = config()
    for group in (item["Group"] for item in data["settings"] if "Group" in item):
        group["child"]["settings"].sort(key=lambda item: (next(iter(item.values()))["name"] or "").casefold())
    with path.open("w", encoding="utf-8", newline="\n") as output:
        output.write(json.dumps(data, ensure_ascii=False, indent=2) + "\n")
    print("Sorted default_config.json child settings by name.")


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, encoding="utf-8", check=True).stdout


def newest_dict_changes(arguments):
    flags = set(arg for arg in arguments if arg.startswith("--"))
    if flags - {"--show-hashes", "--show-diff"}:
        raise ValueError("unknown option for newest-dict-changes")
    numbers = [arg for arg in arguments if not arg.startswith("--")]
    if len(numbers) > 1:
        raise ValueError("give at most one commit count")
    count = int(numbers[0]) if numbers else 1
    if not 1 <= count <= 100:
        raise ValueError("commit count must be from 1 to 100")
    path = "harper-core/dictionary.dict"
    hashes = git("log", "--no-merges", "-n", str(count), "--format=%H", "--", path).splitlines()
    if not hashes:
        raise ValueError("no dictionary commits found")
    if "--show-hashes" in flags:
        print(hashes)
    revisions = [hashes[-1]] if len(hashes) == 1 else [hashes[-1], hashes[-2]]
    diff = git("diff", "--word-diff", "--no-color", "--unified=0", *revisions, "--", path)
    if "--show-diff" in flags:
        print("DIFFSTART\n" + diff + "\nDIFFEND")
    affixes = annotations().copy()
    for line in diff.splitlines():
        match = re.fullmatch(r"(?:\[-(.*?)-\])?(?:\{\+(.*?)\+\})?", line)
        if not match:
            continue
        before, after = match.groups()
        if before and after:
            old_word, _, old_flags = before.partition("/")
            new_word, _, new_flags = after.partition("/")
            if old_word == new_word:
                print(f"CHG {old_word}: /{old_flags} -> /{new_flags}")
                for flag in sorted(set(old_flags) - set(new_flags)):
                    print(f"  REMOVED {flag}: {affixes.get(flag, {}).get('#', '???')}")
                for flag in sorted(set(new_flags) - set(old_flags)):
                    print(f"  ADDED {flag}: {affixes.get(flag, {}).get('#', '???')}")
            else:
                print(f"CHANGED {old_word} -> {new_word}")
        elif before or after:
            entry = before or after
            print(("DEL" if before else "ADD") + " " + entry)


def main():
    if len(sys.argv) < 2:
        raise ValueError("name a helper command")
    name, *args = sys.argv[1:]
    if name == "print-annotations":
        print_annotations()
    elif name == "suggest-annotation" and len(args) == 1:
        suggest_annotation(args[0])
    elif name == "newest-dict-changes":
        newest_dict_changes(" ".join(args).split())
    elif name == "ls-config" and len(args) == 1:
        list_config(args[0])
    elif name == "grep-config" and len(args) == 1:
        grep_config(args[0])
    elif name == "grep-config-settings" and len(args) == 1:
        grep_config_settings(args[0])
    elif name == "sort-config-settings" and not args:
        sort_config_settings()
    else:
        raise ValueError(f"unknown helper command or arguments: {name}")


if __name__ == "__main__":
    if sys.version_info < (3, 7):
        raise SystemExit("Python 3.7 or later is required")
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace")
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"Error: {error}") from error
