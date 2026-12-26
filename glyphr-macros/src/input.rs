use proc_macro2::TokenStream;
use std::collections::BTreeSet;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Error, Ident, LitInt, LitStr, Result, Token, parenthesized};

/// What a size measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Em,
    /// Ascent + descent.
    Px,
}

/// `$crate; "file.ttf", em(16, 32), "a-z", fixed_digits`
pub struct Input {
    pub glyphr: TokenStream,
    pub path: LitStr,
    pub unit: Unit,
    /// Sorted, never empty.
    pub sizes: Vec<u16>,
    pub characters: LitStr,
    /// Sorted, never empty.
    pub chars: Vec<char>,
    pub fixed_digits: bool,
}

/// The same as in glyphr.
const MAX_SIZE: u16 = 1023;

impl Parse for Input {
    fn parse(input: ParseStream) -> Result<Self> {
        let mut glyphr = TokenStream::new();
        while !input.peek(Token![;]) {
            glyphr.extend([input.parse::<proc_macro2::TokenTree>()?]);
        }
        input.parse::<Token![;]>()?;

        let path = input.parse()?;
        input.parse::<Token![,]>()?;
        let (unit, sizes) = parse_sizes(input)?;
        input.parse::<Token![,]>()?;
        let characters: LitStr = input.parse()?;
        let chars = parse_chars(&characters.value())
            .map_err(|message| Error::new(characters.span(), message))?;

        let mut fixed_digits = false;
        if input.parse::<Option<Token![,]>>()?.is_some() && !input.is_empty() {
            let option: Ident = input.parse()?;
            if option != "fixed_digits" {
                return Err(Error::new(
                    option.span(),
                    "the only option is `fixed_digits`",
                ));
            }
            fixed_digits = true;
            input.parse::<Option<Token![,]>>()?;
        }
        Ok(Self {
            glyphr,
            path,
            unit,
            sizes,
            characters,
            chars,
            fixed_digits,
        })
    }
}

fn parse_sizes(input: ParseStream) -> Result<(Unit, Vec<u16>)> {
    const HELP: &str = "expected the sizes to bake, such as `em(16, 32)` or `px(40)`";
    let unit: Ident = input.parse().map_err(|e| Error::new(e.span(), HELP))?;
    let kind = match unit.to_string().as_str() {
        "em" => Unit::Em,
        "px" => Unit::Px,
        _ => return Err(Error::new(unit.span(), HELP)),
    };
    let list;
    parenthesized!(list in input);
    let mut sizes = BTreeSet::new();
    for size in Punctuated::<LitInt, Token![,]>::parse_terminated(&list)? {
        match size.base10_parse() {
            Ok(px @ 1..=MAX_SIZE) => sizes.insert(px),
            _ => {
                let message = format!("a size goes from 1 to {MAX_SIZE} pixels");
                return Err(Error::new(size.span(), message));
            }
        };
    }
    if sizes.is_empty() {
        return Err(Error::new(unit.span(), HELP));
    }
    Ok((kind, sizes.into_iter().collect()))
}

/// `a-z` is a range, a `-` at the start or at the end is a character.
fn parse_chars(text: &str) -> std::result::Result<Vec<char>, String> {
    let text: Vec<char> = text.chars().collect();
    let mut chars = BTreeSet::new();
    let mut rest = text.as_slice();
    while let [first, tail @ ..] = rest {
        if let ['-', last, after @ ..] = tail {
            if first > last {
                return Err(format!("the range `{first}-{last}` is backwards"));
            }
            chars.extend(*first..=*last);
            rest = after;
        } else {
            chars.insert(*first);
            rest = tail;
        }
    }
    if chars.is_empty() {
        return Err("no characters to bake".into());
    }
    if chars.len() > usize::from(u16::MAX) {
        return Err("too many characters".into());
    }
    Ok(chars.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(text: &str) -> String {
        parse_chars(text).unwrap().into_iter().collect()
    }

    fn error(tokens: &str) -> String {
        syn::parse_str::<Input>(tokens).err().unwrap().to_string()
    }

    #[test]
    fn ranges_and_single_characters() {
        assert_eq!(chars("a-e"), "abcde");
        assert_eq!(chars("ca-bb"), "abc");
        assert_eq!(chars("-0-2"), "-012");
        assert_eq!(chars("0-2-"), "-012");
        assert_eq!(chars("°é"), "°é");
        assert_eq!(chars("-"), "-");
        assert!(parse_chars("z-a").is_err());
        assert!(parse_chars("").is_err());
    }

    #[test]
    fn input() {
        let i: Input =
            syn::parse_str(r#"$crate; "a.ttf", px(40, 16, 40), "0-9", fixed_digits,"#).unwrap();
        assert_eq!(i.path.value(), "a.ttf");
        assert_eq!((i.unit, i.sizes), (Unit::Px, vec![16, 40]));
        assert!(i.fixed_digits);
        let i: Input = syn::parse_str(r#"$crate; "a.ttf", em(16), "a","#).unwrap();
        assert_eq!((i.unit, i.fixed_digits), (Unit::Em, false));
    }

    #[test]
    fn mistakes_are_explained() {
        assert!(error(r#"g; "a.ttf", 16, "a""#).contains("em(16, 32)"));
        assert!(error(r#"g; "a.ttf", pt(16), "a""#).contains("em(16, 32)"));
        assert!(error(r#"g; "a.ttf", em(), "a""#).contains("em(16, 32)"));
        assert!(error(r#"g; "a.ttf", em(0), "a""#).contains("1 to 1023"));
        assert!(error(r#"g; "a.ttf", em(1024), "a""#).contains("1 to 1023"));
        assert!(error(r#"g; "a.ttf", em(16), "z-a""#).contains("backwards"));
        assert!(error(r#"g; "a.ttf", em(16), "a", sdf"#).contains("fixed_digits"));
    }
}
