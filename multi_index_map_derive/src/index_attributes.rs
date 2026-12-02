use std::collections::BTreeMap;

use manyhow::bail;
use proc_macro2::Span;
use quote::ToTokens;
use syn::{DeriveInput, Field, Meta, MetaList, Path, Token, parse::ParseBuffer, punctuated::Punctuated, spanned::Spanned};

// Represents whether the index is Ordered or Hashed, ie. whether we use a BTreeMap or a HashMap
//   as the lookup table.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Ordering {
    Hashed,
    Ordered,
}

// Represents whether the index is Unique or NonUnique, ie. whether we allow multiple elements with the same
//   value in this index.
// All these variants end in Unique, even "NonUnique", remove this warning.
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Uniqueness {
    Unique,
    NonUnique,
}

#[derive(Default, Clone, Copy)]
pub(crate) enum Reality {
    #[default]
    Real,
    Synthetic,
}

fn parse_index_kind_ident(path: &Path, ident_buf: &mut String) -> syn::Result<(Ordering, Uniqueness)> {
    match path.get_ident().map(|i| { *ident_buf = i.to_string(); &**ident_buf }) {
        Some("hashed_unique") => Ok((Ordering::Hashed, Uniqueness::Unique)),
        Some("ordered_unique") => Ok((Ordering::Ordered, Uniqueness::Unique)),
        Some("hashed_non_unique") => Ok((Ordering::Hashed, Uniqueness::NonUnique)),
        Some("ordered_non_unique") => Ok((Ordering::Ordered, Uniqueness::NonUnique)),
        _ => bail!(path.span(), "Invalid multi_index attribute, should be one of [hashed_unique, ordered_unique, hashed_non_unique, ordered_non_unique]"),
    }
}

fn parse_index_kind(attr: &syn::Attribute) -> syn::Result<Option<(Ordering, Uniqueness)>> {
    let mut ident_buf = String::new();
    let mut out = None;
    attr.parse_nested_meta(|meta| {
        out = Some(parse_index_kind_ident(&meta.path, &mut ident_buf)?);
        Ok(())
    })?;
    Ok(out)
}

// Get the Ordering and Uniqueness for a given field attribute.
pub(crate) fn get_index_kind(f: &Field) -> syn::Result<Option<(Ordering, Uniqueness, Reality)>> {
    for attr in &f.attrs {
        if attr.path().is_ident("multi_index") {
            let ord_and_uniq = parse_index_kind(attr)?;
            let reality = Reality::default();
            return Ok(ord_and_uniq.map(|(o, u)| (o, u, reality)));
        }
    }
    Ok(None)
}

pub(crate) struct ExtraAttributes {
    pub(crate) derives: Vec<Meta>,
    pub(crate) hasher: Path,
    pub(crate) synthetics: BTreeMap<(Ordering, Uniqueness), Vec<Field>>,
}

impl Default for ExtraAttributes {
    fn default() -> Self {
        Self {
            derives: Default::default(),
            hasher: syn::parse_quote!(::std::collections::hash_map::RandomState),
            synthetics: Default::default(),
        }
    }
}

impl ExtraAttributes {
    /// Add a single trait from `#[multi_index_derive]`
    fn add_derive(&mut self, ident: &proc_macro2::Ident) {
        // We hardcode derive(Default) because this is always possible, so no need to explicitly add it here
        if ident == "Default" {
            return;
        }

        let derive = Meta::List(MetaList {
            path: Path::from(syn::Ident::new("derive", Span::call_site())),
            delimiter: syn::MacroDelimiter::Paren(syn::token::Paren(Span::call_site())),
            tokens: ident.into_token_stream(),
        });

        self.derives.push(derive);
    }
    pub(crate) fn from_derive_input(f: &DeriveInput) -> syn::Result<Self> {
        let mut extra_attrs = ExtraAttributes::default();

        for attr in &f.attrs {
            if attr.path().is_ident("multi_index_derive") {
                attr.parse_nested_meta(|meta| {
                    if let Some(ident) = meta.path.get_ident() {
                        extra_attrs.add_derive(ident);
                    }
                    Ok(())
                })?;
            }

            if attr.path().is_ident("multi_index_hash") {
                attr.parse_nested_meta(|meta| {
                    extra_attrs.hasher = meta.path.clone();
                    Ok(())
                })?;
            }

            if attr.path().is_ident("multi_index_synthetic") {
                let nested = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
                for meta in nested {
                    match meta {
                        Meta::List(meta) => {
                            let mut kind_ident_buf = String::new();
                            let kind = parse_index_kind_ident(&meta.path, &mut kind_ident_buf)?;
                            let fields = meta.parse_args_with(|input: &ParseBuffer<'_>| Punctuated::<Field, Token![,]>::parse_terminated_with(input, Field::parse_named))?;
                            extra_attrs.synthetics.entry(kind).or_default().extend(fields);
                        }
                        _ => bail!(meta.span(), "Unexpected multi_index_synthetic argument")
                    }
                }
            }
        }

        Ok(extra_attrs)
    }
}