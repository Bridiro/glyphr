//! The macro behind `glyphr::font!`. Use it through [glyphr](https://docs.rs/glyphr).

mod bake;
mod input;
mod raster;

use input::Input;
use proc_macro::TokenStream;
use quote::quote;
use syn::parse_macro_input;

/// `glyphr::font!` without the path of glyphr, which comes first here.
#[doc(hidden)]
#[proc_macro]
pub fn font_from(tokens: TokenStream) -> TokenStream {
    let input = parse_macro_input!(tokens as Input);
    let folder = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default();
    let path = std::path::Path::new(&folder).join(input.path.value());
    let font = std::fs::read(&path)
        .map_err(|error| {
            let message = format!("cannot read {}: {error}", path.display());
            syn::Error::new(input.path.span(), message)
        })
        .and_then(|file| bake::bake(&file, &input));
    match font {
        Ok(font) => {
            let glyphr = &input.glyphr;
            let path = path.to_string_lossy();
            quote! {{
                // Makes cargo rebuild when the file changes. It does not end up in the program.
                const _: &[u8] = ::core::include_bytes!(#path);
                use #glyphr::__private as __glyphr;
                #font
            }}
            .into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}
