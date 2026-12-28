//! Reads the struct or enum a derive is written on.

use proc_macro::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};

use crate::code;

/// What is wrong, and where.
pub type Failure = (String, Span);

pub struct Item {
    /// The comments, as an expression of one text.
    pub help: TokenStream,
    pub name: Ident,
    pub options: Options,
    pub parameters: Vec<Parameter>,
    /// What stands after `where`.
    pub bounds: TokenStream,
    pub body: Body,
}

/// A parameter between the angle brackets after the name.
pub struct Parameter {
    /// As it is declared, but without a default: `T: Copy`, `'a` or `const N: usize`.
    pub declared: TokenStream,
    /// As it is used: `T`, `'a` or `N`.
    pub used: TokenStream,
}

pub enum Body {
    Struct(Fields),
    Enum(Vec<Variant>),
}

pub struct Variant {
    pub help: TokenStream,
    pub name: Ident,
    pub options: Options,
    pub fields: Fields,
}

pub enum Fields {
    None,
    /// The fields of `Number(f64)`, whose names are their numbers.
    Unnamed(Vec<Field>),
    /// The fields of `Test { expect: String }`.
    Named(Vec<Field>),
}

pub struct Field {
    pub help: TokenStream,
    pub name: String,
    pub options: Options,
    pub kind: TokenStream,
}

/// What stands in the brackets of `#[json(skip, rename = "type")]` or `#[arg(long)]`.
#[derive(Default)]
pub struct Options(Vec<(Ident, Option<TokenStream>)>);

impl Item {
    pub fn read(input: TokenStream) -> Result<Self, Failure> {
        let mut tokens = Tokens::new(input);

        let (help, options) = tokens.attributes()?;
        tokens.skip_visibility();
        let keyword = tokens.ident("`struct` or `enum`")?;
        let name = tokens.ident("a name")?;
        let parameters = tokens.parameters()?;
        let mut bounds = tokens.bounds();

        let body = match (keyword.to_string().as_str(), tokens.next()) {
            ("enum", Some(TokenTree::Group(group))) => Body::Enum(read_variants(&group)?),
            ("struct", Some(TokenTree::Group(group))) => {
                let fields = Fields::read(&group)?;
                if matches!(fields, Fields::Unnamed(_)) {
                    bounds = tokens.bounds();
                }
                Body::Struct(fields)
            }
            ("struct", _) => Body::Struct(Fields::None),
            _ => {
                return Err((
                    "this can only be derived for a struct or an enum".into(),
                    keyword.span(),
                ));
            }
        };

        Ok(Self {
            help,
            name,
            options,
            parameters,
            bounds,
            body,
        })
    }

    /// The variants, for a derive that needs an enum without parameters.
    pub fn variants(&self) -> Result<&[Variant], Failure> {
        match &self.body {
            Body::Enum(variants) if self.parameters.is_empty() => Ok(variants),
            _ => Err((
                "this can only be derived for an enum without parameters".into(),
                self.name.span(),
            )),
        }
    }

    /// The names of the variants, for a derive that needs all of them to be without fields.
    pub fn names_without_fields(&self) -> Result<Vec<String>, Failure> {
        self.variants()?
            .iter()
            .map(|variant| match variant.fields {
                Fields::None => Ok(variant.name.to_string()),
                _ => Err((
                    "this can only be derived for an enum whose variants have no fields".into(),
                    variant.name.span(),
                )),
            })
            .collect()
    }
}

fn read_variants(body: &Group) -> Result<Vec<Variant>, Failure> {
    let mut tokens = Tokens::new(body.stream());
    let mut variants = Vec::new();

    loop {
        let (help, options) = tokens.attributes()?;
        if tokens.peek().is_none() {
            return Ok(variants);
        }

        let name = tokens.ident("the name of a variant")?;
        let fields = match tokens.peek() {
            Some(TokenTree::Group(group)) => Fields::read(&group.clone())?,
            _ => Fields::None,
        };
        variants.push(Variant {
            help,
            name,
            options,
            fields,
        });

        // The fields and the number after `=`, if any, which can have angle brackets: `1 << 2`.
        while let Some(token) = tokens.next() {
            if is_punct(&token, ',') {
                break;
            }
        }
    }
}

impl Fields {
    fn read(group: &Group) -> Result<Self, Failure> {
        let is_named = group.delimiter() == Delimiter::Brace;
        let mut tokens = Tokens::new(group.stream());
        let mut fields = Vec::new();

        loop {
            let (help, options) = tokens.attributes()?;
            tokens.skip_visibility();
            if tokens.peek().is_none() {
                break;
            }

            let name = if is_named {
                let name = tokens.ident("the name of a field")?;
                // The colon.
                tokens.next();
                name.to_string()
            } else {
                fields.len().to_string()
            };
            fields.push(Field {
                help,
                name,
                options,
                kind: tokens.until_comma(),
            });
        }

        Ok(if is_named {
            Self::Named(fields)
        } else {
            Self::Unnamed(fields)
        })
    }

    pub fn as_slice(&self) -> &[Field] {
        match self {
            Self::None => &[],
            Self::Unnamed(fields) | Self::Named(fields) => fields,
        }
    }
}

impl Options {
    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|(option, _)| option.to_string() == name)
    }

    /// What stands after `name =`.
    pub fn tokens(&self, name: &str) -> Option<TokenStream> {
        self.0
            .iter()
            .find(|(option, _)| option.to_string() == name)
            .and_then(|(_, value)| value.clone())
    }

    /// The text after `name =`.
    pub fn get(&self, name: &str) -> Option<String> {
        self.tokens(name)
            .map(|text| text.to_string().trim_matches('"').to_owned())
    }

    /// Fail if there is another option than these.
    pub fn allow(&self, names: &[&str]) -> Result<(), Failure> {
        match self
            .0
            .iter()
            .find(|(option, _)| !names.contains(&option.to_string().as_str()))
        {
            Some((option, _)) => Err((
                format!("the option `{option}` has no meaning here"),
                option.span(),
            )),
            None => Ok(()),
        }
    }

    fn read(&mut self, group: &Group) -> Result<(), Failure> {
        let mut tokens = Tokens::new(group.stream());

        while tokens.peek().is_some() {
            let name = tokens.ident("an option")?;
            let mut value = tokens.until_comma().into_iter();
            let value = match value.next() {
                None => None,
                Some(equals) if is_punct(&equals, '=') => Some(value.collect()),
                Some(other) => return Err(("expected `=`".into(), other.span())),
            };
            self.0.push((name, value));
        }

        Ok(())
    }
}

fn is_punct(token: &TokenTree, c: char) -> bool {
    matches!(token, TokenTree::Punct(punct) if punct.as_char() == c)
}

/// Whether an identifier appears somewhere in the tokens.
pub fn mentions(stream: &TokenStream, name: &str) -> bool {
    stream.clone().into_iter().any(|token| match token {
        TokenTree::Group(group) => mentions(&group.stream(), name),
        TokenTree::Ident(ident) => ident.to_string() == name,
        _ => false,
    })
}

struct Tokens {
    inner: std::iter::Peekable<proc_macro::token_stream::IntoIter>,
    last: Span,
}

impl Tokens {
    fn new(stream: TokenStream) -> Self {
        Self {
            inner: stream.into_iter().peekable(),
            last: Span::call_site(),
        }
    }

    fn peek(&mut self) -> Option<&TokenTree> {
        self.inner.peek()
    }

    fn next(&mut self) -> Option<TokenTree> {
        let token = self.inner.next();
        if let Some(token) = &token {
            self.last = token.span();
        }
        token
    }

    fn ident(&mut self, what: &str) -> Result<Ident, Failure> {
        match self.next() {
            Some(TokenTree::Ident(ident)) => Ok(ident),
            _ => Err((format!("expected {what}"), self.last)),
        }
    }

    fn next_is_punct(&mut self, c: char) -> bool {
        self.peek().is_some_and(|token| is_punct(token, c))
    }

    /// Read attributes such as `#[default]`, which doc comments are too, and keep the comments and
    /// what is in `#[json(..)]` or `#[arg(..)]`.
    fn attributes(&mut self) -> Result<(TokenStream, Options), Failure> {
        let mut options = Options::default();
        let mut help = TokenStream::new();

        while self.next_is_punct('#') {
            self.next();
            let Some(TokenTree::Group(attribute)) = self.next() else {
                continue;
            };
            let mut attribute = attribute.stream().into_iter();
            let name = attribute.next().map(|name| name.to_string());
            match (name.as_deref(), attribute.next()) {
                (Some("json" | "arg"), Some(TokenTree::Group(group))) => options.read(&group)?,
                (Some("doc"), Some(equals)) if is_punct(&equals, '=') => {
                    help.extend(attribute);
                    help.extend(code(", \"\\n\",", &[]));
                }
                _ => {}
            }
        }

        let help = code("::core::concat!(__HELP)", &[("__HELP", help)]);
        Ok((help, options))
    }

    /// Skip `pub`, and the brackets of `pub(crate)`.
    fn skip_visibility(&mut self) {
        if !matches!(self.peek(), Some(TokenTree::Ident(ident)) if ident.to_string() == "pub") {
            return;
        }
        self.next();
        if matches!(self.peek(), Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis)
        {
            self.next();
        }
    }

    /// Read up to a token that stands outside of all angle brackets, which is not read. Other
    /// brackets are one token.
    fn until(&mut self, is_end: impl Fn(&TokenTree) -> bool) -> TokenStream {
        let mut read = Vec::new();
        let mut depth = 0usize;
        let mut after_hyphen = false;

        while let Some(token) = self.peek() {
            if depth == 0 && is_end(token) {
                break;
            }
            if is_punct(token, '<') {
                depth += 1;
            } else if is_punct(token, '>') && !after_hyphen {
                depth = depth.saturating_sub(1);
            }
            after_hyphen = is_punct(token, '-');
            read.extend(self.next());
        }

        read.into_iter().collect()
    }

    /// Read up to a comma, and past it.
    fn until_comma(&mut self) -> TokenStream {
        let read = self.until(|token| is_punct(token, ','));
        self.next();
        read
    }

    /// Read the parameters between angle brackets, if there are any.
    fn parameters(&mut self) -> Result<Vec<Parameter>, Failure> {
        let mut parameters = Vec::new();
        if !self.next_is_punct('<') {
            return Ok(parameters);
        }
        self.next();

        let ends = |token: &TokenTree| is_punct(token, ',') || is_punct(token, '>');
        loop {
            while self.next_is_punct(',') {
                self.next();
            }
            if self.next_is_punct('>') {
                self.next();
                return Ok(parameters);
            }
            if self.peek().is_none() {
                return Err(("expected `>`".into(), self.last));
            }

            let mut used =
                self.until(|token| ends(token) || is_punct(token, ':') || is_punct(token, '='));
            let mut declared = used.clone();
            declared.extend(self.until(|token| ends(token) || is_punct(token, '=')));
            // The default.
            self.until(ends);

            let mut words = used.clone().into_iter();
            if matches!(words.next(), Some(TokenTree::Ident(word)) if word.to_string() == "const") {
                used = words.collect();
            }
            parameters.push(Parameter { declared, used });
        }
    }

    /// Read what stands after `where`, if there is one.
    fn bounds(&mut self) -> TokenStream {
        if !matches!(self.peek(), Some(TokenTree::Ident(ident)) if ident.to_string() == "where") {
            return TokenStream::new();
        }
        self.next();
        self.until(|token| {
            is_punct(token, ';')
                || matches!(token, TokenTree::Group(group) if group.delimiter() == Delimiter::Brace)
        })
    }
}
