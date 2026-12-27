//! `paste!` joins pieces into one identifier inside a macro's output.
//!
//! Inside `paste! { ... }`, every `[< ... >]` group becomes a single identifier made of its pieces
//! written together: identifiers, numbers and the fragments a `macro_rules!` macro substitutes.
//! A piece may be followed by a modifier:
//!
//! - `:snake` writes `CamelCase` as `camel_case`.
//! - `:camel` writes `snake_case` as `SnakeCase`.
//!
//! The name has to be one the compiler takes as an identifier, in any script. Another is an error:
//!
//! ```compile_fail
//! harper_paste::paste! {
//!     fn [< 2 _times >]() {}
//! }
//! ```
//!
//! ```
//! macro_rules! getter {
//!     ($name:ident) => {
//!         harper_paste::paste! {
//!             fn [< get_ $name >]() -> &'static str { stringify!($name) }
//!         }
//!     };
//! }
//! getter!(width);
//! assert_eq!(get_width(), "width");
//! ```

use std::panic::catch_unwind;

use proc_macro::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};

#[proc_macro]
pub fn paste(input: TokenStream) -> TokenStream {
    match expand(input) {
        Ok(output) => output,
        Err((message, span)) => compile_error(&message, span),
    }
}

fn compile_error(message: &str, span: Span) -> TokenStream {
    let text = format!("::core::compile_error!({message:?});");
    let stream: TokenStream = text.parse().expect("a compile_error! call parses");
    stream
        .into_iter()
        .map(|mut tree| {
            tree.set_span(span);
            tree
        })
        .collect()
}

type Failure = (String, Span);

fn expand(input: TokenStream) -> Result<TokenStream, Failure> {
    let trees: Vec<TokenTree> = input.into_iter().collect();
    let mut output = Vec::with_capacity(trees.len());
    for tree in trees {
        match tree {
            TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket => {
                match pasted(&group)? {
                    Some(ident) => output.push(TokenTree::Ident(ident)),
                    None => output.push(TokenTree::Group(rebuild(&group)?)),
                }
            }
            TokenTree::Group(group) => output.push(TokenTree::Group(rebuild(&group)?)),
            other => output.push(other),
        }
    }
    Ok(output.into_iter().collect())
}

/// The same group with its contents expanded.
fn rebuild(group: &Group) -> Result<Group, Failure> {
    let mut rebuilt = Group::new(group.delimiter(), expand(group.stream())?);
    rebuilt.set_span(group.span());
    Ok(rebuilt)
}

/// The tokens of a stream, with the invisible groups a `macro_rules!` substitution makes opened.
fn flatten(stream: TokenStream, into: &mut Vec<TokenTree>) {
    for tree in stream {
        match tree {
            TokenTree::Group(group) if group.delimiter() == Delimiter::None => {
                flatten(group.stream(), into);
            }
            other => into.push(other),
        }
    }
}

fn is_punct(tree: Option<&TokenTree>, c: char) -> bool {
    matches!(tree, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

/// The identifier a `[< ... >]` group pastes together, or `None` for any other bracket group.
fn pasted(group: &Group) -> Result<Option<Ident>, Failure> {
    let mut tokens = Vec::new();
    flatten(group.stream(), &mut tokens);
    if tokens.len() < 2 || !is_punct(tokens.first(), '<') || !is_punct(tokens.last(), '>') {
        return Ok(None);
    }
    let inner = &tokens[1..tokens.len() - 1];
    if inner.is_empty() {
        return Err(("`[< >]` has nothing to paste".into(), group.span()));
    }

    let mut name = String::new();
    let mut i = 0;
    while i < inner.len() {
        let piece = match &inner[i] {
            TokenTree::Ident(ident) => {
                let text = ident.to_string();
                text.strip_prefix("r#").map_or(text.clone(), str::to_owned)
            }
            TokenTree::Literal(literal) => {
                let text = literal.to_string();
                match text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
                    Some(unquoted) => unquoted.to_owned(),
                    None => text,
                }
            }
            TokenTree::Punct(p) if p.as_char() == '_' => "_".to_owned(),
            other => {
                return Err((
                    format!("`{other}` cannot be part of an identifier"),
                    other.span(),
                ));
            }
        };
        i += 1;
        let piece = if is_punct(inner.get(i), ':') {
            let modifier = match inner.get(i + 1) {
                Some(TokenTree::Ident(m)) => m,
                other => {
                    let span = other.map_or(group.span(), TokenTree::span);
                    return Err(("expected a modifier after `:`".into(), span));
                }
            };
            i += 2;
            match modifier.to_string().as_str() {
                "snake" => snake(&piece),
                "camel" => camel(&piece),
                unknown => {
                    return Err((format!("unknown modifier `{unknown}`"), modifier.span()));
                }
            }
        } else {
            piece
        };
        name.push_str(&piece);
    }

    // The pasted name takes the span of its first piece, like the identifiers it is built from.
    match identifier(&name, inner[0].span()) {
        Some(ident) => Ok(Some(ident)),
        None => Err((format!("`{name}` is not an identifier"), group.span())),
    }
}

/// The name as an identifier, or `None` when the compiler does not take it as one.
///
/// `Ident::new` judges by the compiler's own rule, for the Unicode version it has, and panics for
/// any other name. Alone among names with a `$` it takes `$crate`, which only stands for a crate.
fn identifier(name: &str, span: Span) -> Option<Ident> {
    if name.starts_with('$') {
        return None;
    }
    catch_unwind(|| Ident::new(name, span)).ok()
}

/// `CamelCase` as `camel_case`: an underscore before each capital not already after one.
fn snake(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    let mut prev = '_';
    for c in text.chars() {
        if c.is_uppercase() && prev != '_' {
            out.push('_');
        }
        out.extend(c.to_lowercase());
        prev = c;
    }
    out
}

/// `snake_case` as `SnakeCase`: each part after an underscore starts with a capital.
fn camel(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut capital = true;
    for c in text.chars() {
        if c == '_' {
            capital = true;
        } else if capital {
            out.extend(c.to_uppercase());
            capital = false;
        } else {
            out.push(c);
        }
    }
    out
}
