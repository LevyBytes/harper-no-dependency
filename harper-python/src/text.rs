use std::ops::Range;

use harper_scanner::Scanner;

/// How deeply strings with code in them may be nested. What is deeper is text.
const MAX_DEPTH: usize = 32;

/// Find the comments and the documentation strings in Python code.
///
/// A string is documentation if it is a statement of its own in a module, a class or a function,
/// or after an attribute.
pub fn text(source: &[char]) -> Vec<Range<usize>> {
    let mut reader = Reader {
        scanner: Scanner::new(source),
        found: Vec::new(),
    };
    reader.module();
    reader.found
}

struct Reader<'a> {
    scanner: Scanner<'a>,
    found: Vec<Range<usize>>,
}

/// Statements with the same indentation.
struct Block {
    indent: usize,
    /// Whether it is a module, or the body of a class or a function.
    has_documentation: bool,
    is_after_assignment: bool,
}

/// What a statement is.
#[derive(Clone, Copy, PartialEq)]
enum Statement {
    /// The start of a class or a function, up to its colon.
    Definition,
    /// The start of another block, such as `if x:`.
    Header,
    Assignment,
    Other,
}

impl Reader<'_> {
    fn module(&mut self) {
        let mut blocks = vec![Block {
            indent: 0,
            has_documentation: true,
            is_after_assignment: false,
        }];
        // What the last line has started.
        let mut last = Statement::Other;

        while !self.scanner.is_done() {
            let indent = self.indentation();
            match self.scanner.peek() {
                Some('#') => {
                    self.comment();
                    continue;
                }
                Some('\n') => {
                    self.scanner.skip(1);
                    continue;
                }
                _ => {}
            }

            while blocks.len() > 1 && blocks[blocks.len() - 1].indent > indent {
                blocks.pop();
            }
            if indent > blocks[blocks.len() - 1].indent {
                blocks.push(Block {
                    indent,
                    has_documentation: last == Statement::Definition,
                    is_after_assignment: false,
                });
            }
            let block = blocks.len() - 1;
            last = self.line(&mut blocks[block]);
        }
    }

    /// Read the whitespace at the start of a line, and how wide it is.
    fn indentation(&mut self) -> usize {
        let mut width = 0;
        while let Some(c) = self
            .scanner
            .peek()
            .filter(|c| c.is_whitespace() && *c != '\n')
        {
            width = if c == '\t' {
                (width / 8 + 1) * 8
            } else {
                width + 1
            };
            self.scanner.skip(1);
        }
        width
    }

    fn comment(&mut self) {
        let start = self.scanner.at();
        self.scanner.eat_line();
        self.found.push(self.scanner.range(start));
    }

    /// Read the statements up to the end of the line.
    fn line(&mut self, block: &mut Block) -> Statement {
        let mut body = None;
        loop {
            let block = body.as_mut().unwrap_or(&mut *block);
            self.documentation(block.has_documentation || block.is_after_assignment);
            let statement = self.statement();
            block.is_after_assignment = statement == Statement::Assignment;

            self.spaces();
            match self.scanner.peek() {
                Some('#') => {
                    self.comment();
                    return statement;
                }
                None | Some('\n') => return statement,
                // The body can be in the same line.
                _ if matches!(statement, Statement::Definition | Statement::Header) => {
                    body = Some(Block {
                        indent: 0,
                        has_documentation: statement == Statement::Definition,
                        is_after_assignment: false,
                    });
                }
                _ => {}
            }
        }
    }

    fn spaces(&mut self) {
        self.scanner.eat_while(|c| c.is_whitespace() && c != '\n');
    }

    /// Read a string that is a whole statement. The cursor does not move for anything else.
    fn documentation(&mut self, is_wanted: bool) {
        let start = self.scanner.at();
        self.scanner
            .eat_while(|c| matches!(c, 'r' | 'R' | 'u' | 'U'));
        let Some(quote @ ('"' | '\'')) = self.scanner.peek() else {
            self.scanner.go_to(start);
            return;
        };
        let content = self.string(quote, false, 0);
        self.spaces();
        let is_statement = matches!(self.scanner.peek(), None | Some('\n' | '#' | ';'));
        if !is_statement {
            self.scanner.go_to(start);
        } else if is_wanted && !content.is_empty() {
            self.found.push(content);
        }
    }

    /// Read up to the end of a statement, or up to the end of the start of a block.
    fn statement(&mut self) -> Statement {
        let start = self.scanner.at();
        self.scanner.eat_while(is_in_name);
        let kind = match self
            .scanner
            .since(start)
            .iter()
            .collect::<String>()
            .as_str()
        {
            "def" | "class" => Statement::Definition,
            "async" => Statement::Header,
            "if" | "elif" | "else" | "for" | "while" | "with" | "try" | "except" | "finally"
            | "match" | "case" => Statement::Header,
            _ => Statement::Other,
        };
        let is_async =
            kind == Statement::Header && self.scanner.since(start) == ['a', 's', 'y', 'n', 'c'];
        self.scanner.go_to(start);

        let mut is_definition = kind == Statement::Definition;
        let mut statement = Statement::Other;
        let mut brackets = 0;
        while let Some(c) = self.scanner.peek() {
            if is_in_name(c) {
                let word = self.scanner.at();
                self.scanner.eat_while(is_in_name);
                let word = self.scanner.since(word);
                is_definition |= is_async && *word == ['d', 'e', 'f'];
                if let Some(quote @ ('"' | '\'')) = self.scanner.peek()
                    && word.len() <= 2
                {
                    let has_code = word.iter().any(|c| matches!(c, 'f' | 'F' | 't' | 'T'));
                    self.string(quote, has_code, 0);
                }
                continue;
            }
            match c {
                '#' => {
                    if brackets == 0 {
                        break;
                    }
                    self.comment();
                    continue;
                }
                '"' | '\'' => {
                    self.string(c, false, 0);
                    continue;
                }
                '\n' if brackets == 0 || self.is_before_definition() => break,
                '\\' => self.scanner.skip(1),
                '(' | '[' | '{' => brackets += 1,
                ')' | ']' | '}' => brackets = usize::saturating_sub(brackets, 1),
                ';' if brackets == 0 => {
                    self.scanner.skip(1);
                    break;
                }
                ':' if brackets == 0 && self.scanner.peek_after(1) != Some('=') => {
                    if is_definition || kind != Statement::Other {
                        self.scanner.skip(1);
                        return if is_definition {
                            Statement::Definition
                        } else {
                            Statement::Header
                        };
                    }
                    statement = Statement::Assignment;
                }
                '=' if brackets == 0 => {
                    let is_operator = self
                        .scanner
                        .previous()
                        .is_some_and(|c| "=!<>:+-*/%&|^@".contains(c))
                        || self.scanner.peek_after(1) == Some('=');
                    if !is_operator {
                        statement = Statement::Assignment;
                    }
                }
                _ => {}
            }
            self.scanner.skip(1);
        }
        statement
    }

    /// Whether the next line starts a class or a function, so that a bracket before it has no end.
    fn is_before_definition(&self) -> bool {
        let mut scanner = self.scanner.clone();
        scanner.skip(1);
        scanner.eat_while(|c| matches!(c, ' ' | '\t'));
        ["def ", "class ", "async def "]
            .iter()
            .any(|word| scanner.is_at(word))
    }

    /// Read a string, and return the place of its content.
    fn string(&mut self, quote: char, has_code: bool, depth: usize) -> Range<usize> {
        let long: String = std::iter::repeat_n(quote, 3).collect();
        let is_long = self.scanner.eat(&long);
        let close = if is_long { long } else { quote.to_string() };
        if !is_long {
            self.scanner.skip(1);
        }

        let start = self.scanner.at();
        while let Some(c) = self.scanner.peek() {
            let content = self.scanner.range(start);
            if self.scanner.eat(&close) {
                return content;
            }
            match c {
                '\n' if !is_long => break,
                '\\' => self.scanner.skip(2),
                '{' if has_code && depth < MAX_DEPTH => {
                    // Two brackets are one in the text.
                    if !self.scanner.eat("{{") {
                        self.code_in_string(depth);
                    }
                }
                _ => self.scanner.skip(1),
            }
        }
        self.scanner.range(start)
    }

    /// Read the code in the curly brackets of a string.
    fn code_in_string(&mut self, depth: usize) {
        let mut brackets = 0;
        while let Some(c) = self.scanner.peek() {
            match c {
                '"' | '\'' => {
                    self.string(c, true, depth + 1);
                    continue;
                }
                '\n' => return,
                '{' => brackets += 1,
                '}' => brackets -= 1,
                _ => {}
            }
            self.scanner.skip(1);
            if brackets == 0 {
                return;
            }
        }
    }
}

fn is_in_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
