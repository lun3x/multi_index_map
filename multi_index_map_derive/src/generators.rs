use ::quote::{format_ident, quote};
use ::syn::{parse_quote, Field, Visibility};
use proc_macro2::Ident;
use syn::{Generics, Type};

use crate::index_attributes::{ExtraAttributes, Ordering, Reality, Uniqueness};

// Struct to store generated identifiers for each field.
// These are set once during the initial pass over the indexed fields,
//   then reused in each generator, to reduce work done at compile-time,
//   and to ensure each generator uses the same identifiers.
pub(crate) struct FieldIdents {
    pub(crate) name: Ident,
    pub(crate) index_name: Ident,
    pub(crate) cloned_name: Ident,
    pub(crate) iter_all_name: Ident,
    pub(crate) iter_selected_name: Ident,
}

struct FieldInfo<'a> {
    vis: &'a Visibility,
    ty: &'a Type,
    str: &'a str,
}

pub(crate) type IndexedField = (Field, FieldIdents, Ordering, Uniqueness, Reality);

pub(crate) const EXPECT_NAMED_FIELDS: &str =
    "Internal logic broken, all fields should have named identifiers";

// IMPORTANT NOTE ABOUT BACKING STORE AND INDEX KEYS
// -------------------------------------------------
// The backing storage is a slab (slab::Slab<T>). Slab indices (usize) are stable
// keys, but iteration over the slab (iter/iter_mut) yields only occupied entries
// and may skip over vacant ones ("holes"). Using Iterator::nth() on iter_mut and
// treating the nth yielded element as if it corresponded to a desired slab key
// is incorrect whenever holes exist. This caused panics in non-unique modify paths
// when elements had been removed earlier.
//
// Design choices applied below to fix and harden behavior:
// - For non-unique get_mut_by_: we must return multiple &mut references. We use a
//   single iter_mut() and advance it with .find(|(k,_)| *k == target_idx) for each
//   target index. This preserves aliasing guarantees while traversing the slab in
//   key order and avoids creating multiple concurrent mutable borrows to self._store.
//   Trying to gather &mut via repeated self._store.get_mut(idx) into a Vec leads to
//   borrow-checker violations (E0499: cannot borrow as mutable more than once).
//
// - For non-unique update_by_ and modify_by_: we perform a two-pass approach:
//   1) Collect target indices into a Vec<usize> from the index set at the time of
//      the call (cloning the set for modify_by_ to avoid aliasing with updates).
//   2) First pass: for each idx, get_mut the element and apply the closures. For
//      modify_by_ and update_by_ we also run pre/post index maintenance (for
//      update_by_, only synthetic indexes need it) to keep lookup tables
//      consistent when indexed fields change.
//   3) Second pass: collect immutable & references to return. This avoids returning
//      &mut references from a FnMut closure and prevents the closure from letting
//      references escape (previous attempts hit "captured variable cannot escape
//      FnMut closure body").
//
// These approaches eliminate reliance on nth-offset semantics, respect the borrow
// rules, and keep indexes consistent even in presence of slab holes.

// For each indexed field generate a TokenStream representing the lookup table for that field
// Each lookup table maps it's index to a position in the backing storage,
// or multiple positions in the backing storage in the non-unique indexes.
pub(crate) fn generate_lookup_tables<'a>(
    fields: &'a [IndexedField],
    extra_attrs: &'a ExtraAttributes,
) -> impl Iterator<Item = ::proc_macro2::TokenStream> + 'a {
    fields
        .iter()
        .map(|(f, idents, ordering, uniqueness, _reality)| {
            let ty = &f.ty;
            let index_name = &idents.index_name;

            let field_type = index_field_type(ty, *ordering, *uniqueness, extra_attrs);

            quote! {
                #index_name: #field_type,
            }
        })
}

fn index_field_type(
    ty: &Type,
    ordering: Ordering,
    uniqueness: Uniqueness,
    extra_attrs: &ExtraAttributes,
) -> ::proc_macro2::TokenStream {
    let hasher = extra_attrs.hasher.clone();
    match uniqueness {
        Uniqueness::Unique => match ordering {
            Ordering::Hashed => quote! {
                ::std::collections::HashMap<#ty, usize, #hasher>
            },
            Ordering::Ordered => quote! {
                ::std::collections::BTreeMap<#ty, usize>
            },
        },
        Uniqueness::NonUnique => match ordering {
            Ordering::Hashed => quote! {
                ::std::collections::HashMap<#ty, ::std::collections::BTreeSet<usize>, #hasher>
            },
            Ordering::Ordered => quote! {
                ::std::collections::BTreeMap<#ty, ::std::collections::BTreeSet<usize>>
            },
        },
    }
}

// For each indexed field generate a TokenStream representing initializing the lookup table.
// Used in `with_capacity` initialization
// If lookup table data structures support `with_capacity`, change `default()` and `new()` calls to
//   `with_capacity(n)`
pub(crate) fn generate_lookup_table_init(
    fields: &[IndexedField],
) -> impl Iterator<Item = ::proc_macro2::TokenStream> + '_ {
    fields
        .iter()
        .map(|(_f, idents, ordering, _uniqueness, _reality)| {
            let index_name = &idents.index_name;

            match ordering {
                Ordering::Hashed => quote! {
                    #index_name: ::std::collections::HashMap::default(),
                },
                Ordering::Ordered => quote! {
                    #index_name: ::std::collections::BTreeMap::new(),
                },
            }
        })
}

// For each indexed field generate a TokenStream representing reserving capacity in the lookup table.
// Used in `reserve`
// Currently `BTreeMap::extend_reserve()` is nightly-only and uses the trait default implementation, which does nothing.
// Once this is implemented and stabilized, we will use it here to reserve capacity.
pub(crate) fn generate_lookup_table_reserve(
    fields: &[IndexedField],
) -> impl Iterator<Item = ::proc_macro2::TokenStream> + '_ {
    fields
        .iter()
        .map(|(_f, idents, ordering, _uniqueness, _reality)| {
            let index_name = &idents.index_name;

            match ordering {
                Ordering::Hashed => quote! {
                    self.#index_name.reserve(additional);
                },
                Ordering::Ordered => quote! {},
            }
        })
}

// For each indexed field generate a TokenStream representing shrinking the lookup table.
// Used in `shrink_to_fit`
// For consistency, HashMaps are shrunk to the capacity of the backing storage
// `BTreeMap` does not support shrinking.
pub(crate) fn generate_lookup_table_shrink(
    fields: &[IndexedField],
) -> impl Iterator<Item = ::proc_macro2::TokenStream> + '_ {
    fields
        .iter()
        .map(|(_f, idents, ordering, _uniqueness, _reality)| {
            let index_name = &idents.index_name;

            match ordering {
                Ordering::Hashed => quote! {
                    self.#index_name.shrink_to_fit();
                },
                Ordering::Ordered => quote! {},
            }
        })
}

// For each indexed field generate a TokenStream representing getting the Entry for that field's lookup table
pub(crate) fn generate_entries_for_insert(
    fields: &[IndexedField],
) -> impl Iterator<Item = ::proc_macro2::TokenStream> + '_ {
    fields.iter().map(|(_f, idents, ordering, uniqueness, reality)| {
        let field_value = generate_field_value_clone_access(idents, *reality, &parse_quote!{ elem });
        let index_name = &idents.index_name;
        let entry_name = {
            let field_name = &idents.name;
            format_ident!("{field_name}_entry")
        };

        match uniqueness {
            Uniqueness::Unique => match ordering {
                Ordering::Hashed => {
                    quote! {
                        let #entry_name = match self.#index_name.entry(#field_value) {
                            ::std::collections::hash_map::Entry::Occupied(_) => return Err(::multi_index_map::UniquenessError(elem)),
                            ::std::collections::hash_map::Entry::Vacant(e) => e,
                        };
                    }
                }
                Ordering::Ordered => quote! {
                    let #entry_name = match self.#index_name.entry(#field_value) {
                        ::std::collections::btree_map::Entry::Occupied(_) => return Err(::multi_index_map::UniquenessError(elem)),
                        ::std::collections::btree_map::Entry::Vacant(e) => e,
                    };
                },
            },
            Uniqueness::NonUnique => quote! {},
        }
    })
}

// For each indexed field generate a TokenStream representing inserting the position in the backing storage
//   to that field's lookup table via the entry generated previously
// Unique indexed fields just require a simple insert to the map,
//   whereas non-unique fields require inserting to the container of positions,
//   creating a new container if necessary.
pub(crate) fn generate_inserts_for_entries(
    fields: &[IndexedField],
) -> impl Iterator<Item = ::proc_macro2::TokenStream> + '_ {
    fields
        .iter()
        .map(|(_f, idents, _ordering, uniqueness, reality)| {
            let field_value =
                generate_field_value_clone_access(idents, *reality, &parse_quote! { elem });
            let index_name = &idents.index_name;
            let entry_name = {
                let field_name = &idents.name;
                format_ident!("{field_name}_entry")
            };

            match uniqueness {
                Uniqueness::Unique => quote! {
                    #entry_name.insert(idx);
                },
                Uniqueness::NonUnique => quote! {
                    self.#index_name.entry(#field_value)
                        .or_insert(::std::collections::BTreeSet::new())
                        .insert(idx);
                },
            }
        })
}

// For each indexed field generate a TokenStream
//   representing the removal of an index from that field's lookup table.
// Used in remover. Run after an element is already removed from the backing storage.
// The removed element is given as `elem_orig`
// The index of the removed element in the backing storage before its removal is given as `idx`
// Remove idx from the lookup table:
//   - When the field is unique, check that the index is indeed idx,
//     then delete the corresponding key (elem_orig.#field_name) from the field
//   - When the field is non-unique, get a reference to the container that
//     contains all back storage indices under the same key (elem_orig.#field_name),
//     + If there are more than one indices in the container, remove idx from it
//     + If there is exactly one index in the container, then the index has to be idx,
//       remove the key from the lookup table
pub(crate) fn generate_removes(fields: &[IndexedField]) -> Vec<::proc_macro2::TokenStream> {
    fields
        .iter()
        .map(|(f, idents, _ordering, uniqueness, reality)| {
            let field_name_string = idents.name.to_string();
            let error_msg = format!(
                concat!(
                    "Internal invariants broken, ",
                    "unable to find element in index '{}' despite being present in another"
                ),
                field_name_string
            );
            let index_name = &idents.index_name;
            let field_type = &f.ty;
            let field_value =
                generate_field_value_clone_access(idents, *reality, &parse_quote! { elem_orig });

            match uniqueness {
                Uniqueness::Unique => quote! {
                    let _removed_elem = self.#index_name.remove::<#field_type>(&#field_value);
                },
                Uniqueness::NonUnique => quote! {
                    let key_to_remove = &#field_value;
                    if let Some(elems) = self.#index_name.get_mut::<#field_type>(key_to_remove) {
                        if elems.len() > 1 {
                            if !elems.remove::<usize>(&idx) {
                                panic!(#error_msg);
                            }
                        } else {
                            self.#index_name.remove::<#field_type>(key_to_remove);
                        }
                    }

                },
            }
        })
        .collect()
}

pub(crate) fn generate_field_value_clone_access(
    idents: &FieldIdents,
    reality: Reality,
    alias: &Ident,
) -> ::proc_macro2::TokenStream {
    let field_name = &idents.name;
    match reality {
        Reality::Real => quote! { #alias.#field_name.clone() },
        Reality::Synthetic => quote! { #alias.#field_name() },
    }
}

pub(crate) fn generate_field_value_nonclone_access(
    idents: &FieldIdents,
    reality: Reality,
    alias: &Ident,
) -> ::proc_macro2::TokenStream {
    let field_name = &idents.name;
    match reality {
        Reality::Real => quote! { #alias.#field_name },
        Reality::Synthetic => quote! { #alias.#field_name() },
    }
}

// For each indexed field generate a TokenStream representing the clone the original value,
//   so that we can compare after the modify is applied and adjust lookup tables as necessary
pub(crate) fn generate_pre_modifies<'a>(
    fields: impl IntoIterator<Item = &'a IndexedField>,
) -> Vec<::proc_macro2::TokenStream> {
    fields
        .into_iter()
        .map(|(_, idents, _, _, reality)| {
            let field_value =
                generate_field_value_clone_access(idents, *reality, &parse_quote! { elem });
            let orig_ident = &idents.cloned_name;

            quote! { let #orig_ident = #field_value; }
        })
        .collect::<Vec<_>>()
}

// For each indexed field generate a TokenStream representing the combined remove and insert from that
//   field's lookup table.
// Used in modifier. Run after an element is already modified in the backing storage.
// The fields of the original element are stored in `orig_#field_name`
// The element after change is stored in reference `elem` (inside the backing storage).
// The index of `elem` in the backing storage is `idx`
// For each field, only make changes if `elem.#field_name` and `orig_#field_name` are not equal
//   - When the field is unique, remove the old key and insert idx under the new key
//     (if new key already exists, panic!)
//   - When the field is non-unique, remove idx from the container associated with the old key
//     + if the container is empty after removal, remove the old key, and insert idx to the new key
//       (create a new container if necessary)
pub(crate) fn generate_post_modifies<'a>(
    fields: impl IntoIterator<Item = &'a IndexedField>,
) -> Vec<::proc_macro2::TokenStream> {
    fields.into_iter().map(|(f, idents, _ordering, uniqueness, reality)| {
        let field_value = generate_field_value_clone_access(idents, *reality, &parse_quote! { elem });
        let field_value_ref = generate_field_value_nonclone_access(idents, *reality, &parse_quote! { elem });
        let field_name_string = idents.name.to_string();
        let orig_ident = &idents.cloned_name;
        let index_name = &idents.index_name;
        let field_type = &f.ty;
        let error_msg = format!(
            concat!(
                "Internal invariants broken, ",
                "unable to find element in index '{}' despite being present in another"
            ),
            field_name_string
        );

        match uniqueness {
            Uniqueness::Unique => quote! {
                if #field_value_ref != #orig_ident {
                    let idx = self.#index_name.remove::<#field_type>(&#orig_ident).expect(#error_msg);
                    let orig_elem_idx = self.#index_name.insert(#field_value, idx);
                    if orig_elem_idx.is_some() {
                        panic!(
                            "Unable to insert element, uniqueness constraint violated on field '{}'",
                            #field_name_string
                        );
                    }
                }
            },
            Uniqueness::NonUnique => quote! {
                if #field_value_ref != #orig_ident {
                    let idxs = self.#index_name.get_mut::<#field_type>(&#orig_ident).expect(#error_msg);
                    if idxs.len() > 1 {
                        if !(idxs.remove::<usize>(&idx)) {
                            panic!(#error_msg);
                        }
                    } else {
                        self.#index_name.remove::<#field_type>(&#orig_ident);
                    }
                    self.#index_name.entry(#field_value)
                        .or_insert(::std::collections::BTreeSet::new())
                        .insert(idx);
                }
            },
        }
    }).collect()
}

pub(crate) fn generate_clears(
    fields: &[IndexedField],
) -> impl Iterator<Item = ::proc_macro2::TokenStream> + '_ {
    fields
        .iter()
        .map(|(_f, idents, _ordering, _uniqueness, _reality)| {
            let index_name = &idents.index_name;

            quote! {
                self.#index_name.clear();
            }
        })
}

// TokenStream representing the keys_ accessor for possible values of this field.
fn generate_field_key_getter(
    field_idents: &FieldIdents,
    field_info: &FieldInfo,
    ordering: Ordering,
    uniqueness: Uniqueness,
) -> proc_macro2::TokenStream {
    let getter_name = format_ident!("keys_{}", &field_idents.name);
    let index_name = &field_idents.index_name;
    let field_vis = &field_info.vis;
    let field_type = &field_info.ty;

    // TokenStream representing the actual type of the iterator
    let iter_type = match uniqueness {
        Uniqueness::Unique => match ordering {
            Ordering::Hashed => {
                quote! {::std::collections::hash_map::Keys<'__mim_iter_lifetime, #field_type, usize>}
            }
            Ordering::Ordered => {
                quote! {::std::collections::btree_map::Keys<'__mim_iter_lifetime, #field_type, usize>}
            }
        },
        Uniqueness::NonUnique => match ordering {
            Ordering::Hashed => {
                quote! {::std::collections::hash_map::Keys<'__mim_iter_lifetime, #field_type, ::std::collections::BTreeSet::<usize>>}
            }
            Ordering::Ordered => {
                quote! {::std::collections::btree_map::Keys<'__mim_iter_lifetime, #field_type, ::std::collections::BTreeSet::<usize>>}
            }
        },
    };

    quote! {
        #field_vis fn #getter_name<'__mim_iter_lifetime>(&'__mim_iter_lifetime self) -> #iter_type {
            self.#index_name.keys()
        }
    }
}

// TokenStream representing the get_by_ accessor for this field.
// For non-unique indexes we must use an iterator.
fn generate_field_getter(
    field_idents: &FieldIdents,
    field_info: &FieldInfo,
    element_name: &Ident,
    ordering: Ordering,
    uniqueness: Uniqueness,
    generics: &Generics,
    iter_generics: &Generics,
) -> proc_macro2::TokenStream {
    let getter_name = format_ident!("get_by_{}", &field_idents.name);
    let index_name = &field_idents.index_name;
    let iterator_name = &field_idents.iter_selected_name;
    let field_vis = &field_info.vis;
    let field_type = &field_info.ty;
    let (_, types, _) = generics.split_for_impl();
    let (_, iter_types, _) = iter_generics.split_for_impl();

    let key_bounds = match ordering {
        Ordering::Hashed => quote! {
            __MultiIndexMapKeyType: ::std::hash::Hash + Eq + ?Sized
        },
        Ordering::Ordered => quote! {
            __MultiIndexMapKeyType: Ord + ?Sized
        },
    };

    match uniqueness {
        Uniqueness::Unique => quote! {
            #field_vis fn #getter_name<__MultiIndexMapKeyType>(&self, key: &__MultiIndexMapKeyType) -> Option<&#element_name #types>
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                Some(&self._store[*self.#index_name.get(key)?])
            }
        },
        Uniqueness::NonUnique => quote! {
            #field_vis fn #getter_name<'__mim_iter_lifetime, __MultiIndexMapKeyType>(&'__mim_iter_lifetime self, key: &__MultiIndexMapKeyType) -> #iterator_name #iter_types
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                static EMPTY: &'static ::std::collections::btree_set::BTreeSet<usize> = &::std::collections::btree_set::BTreeSet::new();
                #iterator_name { _store_ref: &self._store, _iter: self.#index_name.get(key).unwrap_or(EMPTY).iter() }
            }
        },
    }
}

// TokenStream representing the get_mut_by_ accessor for this field.
fn generate_field_mut_getter(
    field_idents: &FieldIdents,
    field_info: &FieldInfo,
    ordering: Ordering,
    uniqueness: Uniqueness,
    unindexed_types: &[&Type],
    unindexed_idents: &[&Ident],
) -> proc_macro2::TokenStream {
    let mut_getter_name = format_ident!("get_mut_by_{}", &field_idents.name);
    let index_name = &field_idents.index_name;
    let field_vis = &field_info.vis;
    let field_type = &field_info.ty;
    let field_name_str = &field_info.str;
    let key_bounds = match ordering {
        Ordering::Hashed => quote! {
            __MultiIndexMapKeyType: ::std::hash::Hash + Eq + ?Sized
        },
        Ordering::Ordered => quote! {
            __MultiIndexMapKeyType: Ord + ?Sized
        },
    };

    match uniqueness {
        Uniqueness::Unique => quote! {
            #field_vis fn #mut_getter_name<__MultiIndexMapKeyType>(
                &mut self,
                key: &__MultiIndexMapKeyType,
            ) -> Option<(#(&mut #unindexed_types,)*)>
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                let elem = &mut self._store[*self.#index_name.get(key)?];
                Some((#(&mut elem.#unindexed_idents,)*))
            }
        },
        Uniqueness::NonUnique => quote! {
            #field_vis fn #mut_getter_name<__MultiIndexMapKeyType>(
                &mut self,
                key: &__MultiIndexMapKeyType,
            ) -> Vec<(#(&mut #unindexed_types,)*)>
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                if let Some(idxs) = self.#index_name.get(key) {
                    // Use a single iterator over the slab and advance it to each desired key,
                    // matching by slab index to safely build multiple &mut refs without UB.
                    // Avoids E0499 (multiple mutable borrows) that would arise from repeatedly
                    // calling self._store.get_mut(idx) and collecting &mut refs simultaneously.
                    let mut out = Vec::with_capacity(idxs.len());
                    let mut it = self._store.iter_mut();
                    for &target in idxs {
                        match it.by_ref().find(|(k, _)| *k == target) {
                            Some((_k, elem)) => {
                                out.push((#(&mut elem.#unindexed_idents,)*));
                            }
                            None => {
                                panic!(
                                    "Internal invariants broken, unable to find element at index {} in store despite being present in index '{}'",
                                    target,
                                    #field_name_str
                                );
                            }
                        }
                    }
                    out
                } else {
                    Vec::new()
                }
            }
        },
    }
}

// TokenStream representing the remove_by_ accessor for this field.
// For non-unique indexes we must go through all matching elements and find their positions,
// in order to return a Vec elements from the backing storage.
//      - get the back storage index(s)
//      - mark the index(s) as unused in back storage
//      - remove the index(s) from all fields
//      - return the element(s)
fn generate_field_remover(
    field_idents: &FieldIdents,
    field_info: &FieldInfo,
    element_name: &Ident,
    ordering: Ordering,
    uniqueness: Uniqueness,
    removes: &[proc_macro2::TokenStream],
    generics: &Generics,
) -> proc_macro2::TokenStream {
    let remover_name = format_ident!("remove_by_{}", &field_idents.name);
    let index_name = &field_idents.index_name;
    let field_vis = &field_info.vis;
    let field_type = &field_info.ty;
    let (_, types, _) = generics.split_for_impl();
    let key_bounds = match ordering {
        Ordering::Hashed => quote! {
            __MultiIndexMapKeyType: ::std::hash::Hash + Eq + ?Sized
        },
        Ordering::Ordered => quote! {
            __MultiIndexMapKeyType: Ord + ?Sized
        },
    };

    match uniqueness {
        Uniqueness::Unique => quote! {
            #field_vis fn #remover_name<__MultiIndexMapKeyType>(
                &mut self,
                key: &__MultiIndexMapKeyType,
            ) -> Option<#element_name #types>
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                let idx = self.#index_name.remove::<__MultiIndexMapKeyType>(key)?;
                let elem_orig = self._store.remove(idx);
                #(#removes)*
                Some(elem_orig)
            }
        },
        Uniqueness::NonUnique => quote! {
            #field_vis fn #remover_name<__MultiIndexMapKeyType>(
                &mut self,
                key: &__MultiIndexMapKeyType,
            ) -> Vec<#element_name #types>
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                if let Some(idxs) = self.#index_name.remove::<__MultiIndexMapKeyType>(key) {
                    let mut elems = Vec::with_capacity(idxs.len());
                    for idx in idxs {
                        let elem_orig = self._store.remove(idx);
                        #(#removes)*
                        elems.push(elem_orig)
                    }
                    elems
                } else {
                    Vec::new()
                }
            }
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn generate_field_updater(
    field_idents: &FieldIdents,
    field_info: &FieldInfo,
    element_name: &Ident,
    ordering: Ordering,
    uniqueness: Uniqueness,
    unindexed_types: &[&Type],
    unindexed_idents: &[&Ident],
    updater_pre_modifies: &[proc_macro2::TokenStream],
    updater_post_modifies: &[proc_macro2::TokenStream],
    generics: &Generics,
) -> proc_macro2::TokenStream {
    let updater_name = format_ident!("update_by_{}", &field_idents.name);
    let index_name = &field_idents.index_name;
    let field_vis = &field_info.vis;
    let field_type = &field_info.ty;
    let field_name_str = &field_info.str;
    let (_, element_types, _) = generics.split_for_impl();

    let key_bounds = match ordering {
        Ordering::Hashed => quote! {
            __MultiIndexMapKeyType: ::std::hash::Hash + Eq + ?Sized
        },
        Ordering::Ordered => quote! {
            __MultiIndexMapKeyType: Ord + ?Sized
        },
    };

    match uniqueness {
        Uniqueness::Unique => quote! {
            #field_vis fn #updater_name<__MultiIndexMapKeyType>(
                &mut self,
                key: &__MultiIndexMapKeyType,
                f: impl FnOnce(#(&mut #unindexed_types,)*)
            ) -> Option<&#element_name #element_types>
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                let idx = *self.#index_name.get(key)?;
                let elem = &mut self._store[idx];
                #(#updater_pre_modifies)*
                f(#(&mut elem.#unindexed_idents,)*);
                #(#updater_post_modifies)*
                Some(elem)
            }
        },
        Uniqueness::NonUnique => quote! {
            #field_vis fn #updater_name<__MultiIndexMapKeyType>(
                &mut self,
                key: &__MultiIndexMapKeyType,
                mut f: impl FnMut(#(&mut #unindexed_types,)*)
            ) -> Vec<&#element_name #element_types>
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                let idxs_ref = match self.#index_name.get(key) {
                    Some(container) => container,
                    None => return Vec::new(),
                };

                // Two-pass approach to satisfy the borrow checker and avoid aliasing:
                // 1) clone indices to a Vec so we have a stable snapshot even if the index
                //    structure changes (e.g. a synthetic index keyed on the updated fields),
                // 2) mutate each target via get_mut,
                // 3) collect & references to return in a second pass.
                let targets: ::std::vec::Vec<usize> = idxs_ref.iter().copied().collect();

                for &idx in &targets {
                    if let Some(elem) = self._store.get_mut(idx) {
                        #(#updater_pre_modifies)*
                        f(#(&mut elem.#unindexed_idents,)*);
                        #(#updater_post_modifies)*
                    } else {
                        panic!(
                            "Internal invariants broken, unable to find element at index {} in store despite being present in index '{}'",
                            idx,
                            #field_name_str
                        );
                    }
                }

                let mut refs = ::std::vec![];
                refs.reserve(targets.len());
                for &idx in &targets {
                    refs.push(&self._store[idx]);
                }
                refs
            }
        },
    }
}

// TokenStream representing the modify_by_ accessor for this field.
//      - obtain mutable reference (s) of the element
//      - apply changes to the reference(s)
//      - for each changed element, update all changed fields
//      - return the modified item(s) as references
#[allow(clippy::too_many_arguments)]
fn generate_field_modifier(
    field_idents: &FieldIdents,
    field_info: &FieldInfo,
    element_name: &Ident,
    ordering: Ordering,
    uniqueness: Uniqueness,
    pre_modifies: &[proc_macro2::TokenStream],
    post_modifies: &[proc_macro2::TokenStream],
    generics: &Generics,
) -> proc_macro2::TokenStream {
    let modifier_name = format_ident!("modify_by_{}", &field_idents.name);
    let index_name = &field_idents.index_name;
    let field_vis = &field_info.vis;
    let field_type = &field_info.ty;
    let field_name_str = &field_info.str;
    let (_, types, _) = generics.split_for_impl();
    let key_bounds = match ordering {
        Ordering::Hashed => quote! {
            __MultiIndexMapKeyType: ::std::hash::Hash + Eq + ?Sized
        },
        Ordering::Ordered => quote! {
            __MultiIndexMapKeyType: Ord + ?Sized
        },
    };

    match uniqueness {
        Uniqueness::Unique => quote! {
            #field_vis fn #modifier_name<__MultiIndexMapKeyType>(
                &mut self,
                key: &__MultiIndexMapKeyType,
                f: impl FnOnce(&mut #element_name #types)
            ) -> Option<&#element_name #types>
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                let idx = *self.#index_name.get(key)?;
                let elem = &mut self._store[idx];
                #(#pre_modifies)*
                f(elem);
                #(#post_modifies)*
                Some(elem)
            }
        },
        Uniqueness::NonUnique => quote! {
            #field_vis fn #modifier_name<__MultiIndexMapKeyType>(
                &mut self,
                key: &__MultiIndexMapKeyType,
                mut f: impl FnMut(&mut #element_name #types)
            ) -> Vec<&#element_name #types>
            where
                #field_type: ::std::borrow::Borrow<__MultiIndexMapKeyType>,
                #key_bounds,
            {
                let idxs_set = match self.#index_name.get(key) {
                    Some(container) => container.clone(), // clone to decouple from mutations during post_modifies
                    None => return Vec::new(),
                };

                // Two-pass approach for modify_by_:
                // - Work from a stable list of slab indices (targets) captured before any modifications.
                // - First pass applies the user closure and updates indices (pre_/post_modifies) in-place
                //   using direct keyed access (self._store.get_mut(idx)). This avoids relying on iterator
                //   position and is robust to holes in the slab.
                // - Second pass collects immutable references to the modified elements to return.
                let targets: ::std::vec::Vec<usize> = idxs_set.iter().copied().collect();

                for &idx in &targets {
                    if let Some(elem) = self._store.get_mut(idx) {
                        #(#pre_modifies)*
                        f(elem);
                        #(#post_modifies)*
                    } else {
                        panic!(
                            "Internal invariants broken, unable to find element at index {} in store despite being present in index '{}'",
                            idx,
                            #field_name_str
                        );
                    }
                }

                let mut refs = ::std::vec::Vec::with_capacity(targets.len());
                for &idx in &targets {
                    refs.push(&self._store[idx]);
                }
                refs
            }
        },
    }
}

fn generate_field_iter_getter(
    field_idents: &FieldIdents,
    field_info: &FieldInfo,
    ordering: Ordering,
    iter_generics: &Generics,
) -> proc_macro2::TokenStream {
    let iter_getter_name = format_ident!("iter_by_{}", &field_idents.name);
    let iter_name = &field_idents.iter_all_name;
    let index_name = &field_idents.index_name;
    let field_vis = &field_info.vis;
    let (_, iter_types, _) = iter_generics.split_for_impl();

    let iterator_def = match ordering {
        Ordering::Hashed => quote! {
            #iter_name {
                _store_ref: &self._store,
                _iter: self.#index_name.iter(),
                _inner_iter: None,
            }
        },
        Ordering::Ordered => quote! {
            #iter_name {
                _store_ref: &self._store,
                _iter: self.#index_name.iter(),
                _iter_rev: self.#index_name.iter().rev(),
                _inner_iter: None,
            }
        },
    };

    quote! {
        #field_vis fn #iter_getter_name<'__mim_iter_lifetime>(&'__mim_iter_lifetime self) -> #iter_name #iter_types {
            #iterator_def
        }
    }
}

pub(crate) fn generate_iter_mut(
    iter_mut_name: &proc_macro2::Ident,
    element_name: &proc_macro2::Ident,
    element_vis: &Visibility,
    unindexed_types: &[&Type],
    unindexed_idents: &[&Ident],
    generics: &Generics,
    iter_generics: &Generics,
) -> proc_macro2::TokenStream {
    let (_, types, _) = generics.split_for_impl();
    let (iter_impls, iter_types, iter_where_clause) = iter_generics.split_for_impl();

    quote! {
        #element_vis struct #iter_mut_name #iter_impls (::multi_index_map::slab::IterMut<'__mim_iter_lifetime, #element_name #types>);

        impl #iter_impls Iterator for #iter_mut_name #iter_types #iter_where_clause {
            type Item = (#(&'__mim_iter_lifetime mut #unindexed_types,)*);

            fn next(&mut self) -> Option<Self::Item> {
                self.0.next().map(|(_, elem)| (#(&mut elem.#unindexed_idents,)*))
            }
        }

        impl #iter_impls DoubleEndedIterator for #iter_mut_name #iter_types #iter_where_clause {
            fn next_back(&mut self) -> Option<Self::Item> {
                self.0.next_back().map(|(_, elem)| (#(&mut elem.#unindexed_idents,)*))
            }
        }

        impl #iter_impls ExactSizeIterator for #iter_mut_name #iter_types #iter_where_clause {
            fn len(&self) -> usize {
                self.0.len()
            }
        }

        impl #iter_impls std::iter::FusedIterator for #iter_mut_name #iter_types #iter_where_clause {
        }
    }
}

// For each indexed field generate a TokenStream representing all the accessors
//   for the underlying storage via that field's lookup table.
#[allow(clippy::too_many_arguments)]
pub(crate) fn generate_accessors<'a>(
    indexed_fields: &'a [IndexedField],
    unindexed_types: &'a [&Type],
    unindexed_idents: &'a [&Ident],
    element_name: &'a proc_macro2::Ident,
    removes: &'a [proc_macro2::TokenStream],
    pre_modifies: &'a [proc_macro2::TokenStream],
    post_modifies: &'a [proc_macro2::TokenStream],
    updater_pre_modifies: &'a [proc_macro2::TokenStream],
    updater_post_modifies: &'a [proc_macro2::TokenStream],
    generics: &'a Generics,
    iter_generics: &'a Generics,
) -> impl Iterator<Item = proc_macro2::TokenStream> + 'a {
    indexed_fields
        .iter()
        .map(move |(f, idents, ordering, uniqueness, _reality)| {
            let (ordering, uniqueness) = (*ordering, *uniqueness);
            let field_info = FieldInfo {
                vis: &f.vis,
                ty: &f.ty,
                str: &idents.name.to_string(),
            };

            let field_getter = generate_field_getter(
                idents,
                &field_info,
                element_name,
                ordering,
                uniqueness,
                generics,
                iter_generics,
            );

            let field_mut_getter = generate_field_mut_getter(
                idents,
                &field_info,
                ordering,
                uniqueness,
                unindexed_types,
                unindexed_idents,
            );

            let field_remover = generate_field_remover(
                idents,
                &field_info,
                element_name,
                ordering,
                uniqueness,
                removes,
                generics,
            );

            let field_updater = generate_field_updater(
                idents,
                &field_info,
                element_name,
                ordering,
                uniqueness,
                unindexed_types,
                unindexed_idents,
                updater_pre_modifies,
                updater_post_modifies,
                generics,
            );

            let field_modifier = generate_field_modifier(
                idents,
                &field_info,
                element_name,
                ordering,
                uniqueness,
                pre_modifies,
                post_modifies,
                generics,
            );

            let field_keyer = generate_field_key_getter(idents, &field_info, ordering, uniqueness);

            let iter_getter =
                generate_field_iter_getter(idents, &field_info, ordering, iter_generics);

            // Put all these TokenStreams together, and put a TokenStream representing the iter_by_ accessor
            //   on the end.
            quote! {
                #field_getter

                #field_mut_getter

                #field_remover

                #field_modifier

                #field_updater

                #iter_getter

                #field_keyer
            }
        })
}

// For each indexed field generate a TokenStream representing the Iterator over the backing storage
//   via that field,
// accessing only the elements that are in a particular index bucket.
pub(crate) fn generate_iterators_for_filtering<'a>(
    fields: &'a [IndexedField],
    element_name: &'a proc_macro2::Ident,
    generics: &'a Generics,
    iter_generics: &'a Generics,
) -> impl Iterator<Item = proc_macro2::TokenStream> + 'a {
    let (_, element_types, _) = generics.split_for_impl();
    let (iter_impls, iter_types, iter_where_clause) = iter_generics.split_for_impl();

    fields.iter().filter_map(move |(f, idents, _ordering, uniqueness, _reality)| {
        let field_vis = &f.vis;
        let iter_name = &idents.iter_selected_name;

        match uniqueness {
            Uniqueness::Unique => return None,
            Uniqueness::NonUnique => {}
        }

        let iter_type = quote! {::std::collections::btree_set::Iter<'__mim_iter_lifetime, usize>};

        // TokenStream representing the iterator over each indexed field.
        // We have a different iterator type for each indexed field. Each one wraps the standard Iterator for
        //   that lookup table, but adds in:
        // A reference to the backing store, so we can return references to the elements we are interested in.

        Some(quote! {
            #field_vis struct #iter_name #iter_impls #iter_where_clause {
                _store_ref: &'__mim_iter_lifetime ::multi_index_map::slab::Slab<#element_name #element_types>,
                _iter: #iter_type,
            }

            impl #iter_impls Iterator for #iter_name #iter_types #iter_where_clause {
                type Item = &'__mim_iter_lifetime #element_name #element_types;
                fn next(&mut self) -> Option<Self::Item> {
                    Some(&self._store_ref[*self._iter.next()?])
                }
            }

            impl #iter_impls DoubleEndedIterator for #iter_name #iter_types #iter_where_clause {
                fn next_back(&mut self) -> Option<Self::Item> {
                    Some(&self._store_ref[*self._iter.next_back()?])
                }
            }
        })
    })
}

// For each indexed field generate a TokenStream representing the Iterator over the backing storage
//   via that field,
// such that the elements are accessed in an order defined by the index rather than the backing storage.
pub(crate) fn generate_iterators_for_order<'a>(
    fields: &'a [IndexedField],
    element_name: &'a proc_macro2::Ident,
    generics: &'a Generics,
    iter_generics: &'a Generics,
) -> impl Iterator<Item = proc_macro2::TokenStream> + 'a {
    let (_, element_types, _) = generics.split_for_impl();
    let (iter_impls, iter_types, iter_where_clause) = iter_generics.split_for_impl();

    fields.iter().map(move |(f, idents, ordering, uniqueness, _reality)| {
        let field_vis = &f.vis;
        let field_name_string = idents.name.to_string();
        let error_msg = format!(
            "Internal invariants broken, found empty slice in non_unique index '{field_name_string}'"
        );
        let iter_name = &idents.iter_all_name;
        let ty = &f.ty;

        // TokenStream representing the actual type of the iterator
        let iter_type = match uniqueness {
            Uniqueness::Unique => match ordering {
                Ordering::Hashed => quote! {::std::collections::hash_map::Iter<'__mim_iter_lifetime, #ty, usize>},
                Ordering::Ordered => quote! {::std::collections::btree_map::Iter<'__mim_iter_lifetime, #ty, usize>},
            },
            Uniqueness::NonUnique => match ordering {
                Ordering::Hashed => {
                    quote! {::std::collections::hash_map::Iter<'__mim_iter_lifetime, #ty, ::std::collections::BTreeSet::<usize>>}
                }
                Ordering::Ordered => {
                    quote! {::std::collections::btree_map::Iter<'__mim_iter_lifetime, #ty, ::std::collections::BTreeSet::<usize>>}
                }
            },
        };

        // TokenStream representing the logic for performing iteration.
        let iter_action = match uniqueness {
            Uniqueness::Unique => quote! { Some(&self._store_ref[*self._iter.next()?.1]) },
            Uniqueness::NonUnique => quote! {
                // If we have an inner_iter already, then get the next (optional) value from it.
                let inner_next = if let Some(inner_iter) = &mut self._inner_iter {
                    inner_iter.next()
                } else {
                    None
                };

                // If we have the next value, find it in the backing store.
                if let Some(next_index) = inner_next {
                    Some(&self._store_ref[*next_index])
                } else {
                    let hashmap_next = self._iter.next()?;
                    self._inner_iter = Some(Box::new(hashmap_next.1.iter()));
                    Some(&self._store_ref[*self._inner_iter.as_mut().unwrap().next().expect(#error_msg)])
                }
            },
        };

        let rev_iter_action = match uniqueness {
            Uniqueness::Unique => quote! {
                Some(&self._store_ref[*self._iter_rev.next()?.1])
            },
            Uniqueness::NonUnique => quote! {
                let inner_back = if let Some(inner_iter) = &mut self._inner_iter {
                    inner_iter.next_back()
                } else {
                    None
                };

                if let Some(back_index) = inner_back {
                    Some(&self._store_ref[*back_index])
                } else {
                    let hashmap_back = self._iter_rev.next()?;
                    self._inner_iter = Some(Box::new(hashmap_back.1.iter()));
                    Some(&self._store_ref[*self._inner_iter.as_mut().unwrap().next_back().expect(#error_msg)])
                }
            },
        };

        // TokenStream representing the iterator over each indexed field.
        // We have a different iterator type for each indexed field. Each one wraps the standard Iterator for
        //   that lookup table, but adds in a couple of things:
        // First we maintain a reference to the backing store, so we can return references to the elements we
        //   are interested in.
        // Second we maintain an optional inner_iter, only used for non-unique indexes. This is used to
        //   iterate through the container of matching elements for a given index value.
        // For ordered indices, we use _iter_rev to store a reversed iterator of the index field
        match ordering {
            // HashMap does not implement the DoubleEndedIterator trait,
            Ordering::Hashed => quote! {
                #field_vis struct #iter_name #iter_impls #iter_where_clause {
                    _store_ref: &'__mim_iter_lifetime ::multi_index_map::slab::Slab<#element_name #element_types>,
                    _iter: #iter_type,
                    _inner_iter: Option<Box<dyn ::std::iter::Iterator<Item=&'__mim_iter_lifetime usize> + '__mim_iter_lifetime>>,
                }

                impl #iter_impls Iterator for #iter_name #iter_types #iter_where_clause {
                    type Item = &'__mim_iter_lifetime #element_name #element_types;
                    fn next(&mut self) -> Option<Self::Item> {
                        #iter_action
                    }
                }
            },
            Ordering::Ordered => quote! {
                #field_vis struct #iter_name #iter_impls #iter_where_clause {
                    _store_ref: &'__mim_iter_lifetime ::multi_index_map::slab::Slab<#element_name #element_types>,
                    _iter: #iter_type,
                    _iter_rev: ::std::iter::Rev<#iter_type>,
                    _inner_iter: Option<Box<dyn ::std::iter::DoubleEndedIterator<Item=&'__mim_iter_lifetime usize> +'__mim_iter_lifetime>>,
                }

                impl #iter_impls Iterator for #iter_name #iter_types #iter_where_clause {
                    type Item = &'__mim_iter_lifetime #element_name #element_types;
                    fn next(&mut self) -> Option<Self::Item> {
                        #iter_action
                    }
                }

                impl #iter_impls DoubleEndedIterator for #iter_name #iter_types #iter_where_clause {
                    fn next_back(&mut self) -> Option<Self::Item> {
                        #rev_iter_action
                    }
                }
            },
        }
    })
}

// Method returning the mutable iterator. Omitted when synthetic indexes exist,
// since their keys may depend on the unindexed fields this iterator yields as &mut.
pub(crate) fn generate_iter_mut_method(
    iter_mut_name: &proc_macro2::Ident,
    element_vis: &syn::Visibility,
    iter_generics: &Generics,
) -> proc_macro2::TokenStream {
    let (_, iter_types, _) = iter_generics.split_for_impl();
    quote! {
        /// SAFETY:
        /// It is safe to mutate the non-indexed fields,
        /// however mutating any of the indexed fields will break the internal invariants.
        /// If the indexed fields need to be changed, the modify() method must be used.
        #element_vis fn iter_mut<'__mim_iter_lifetime>(&'__mim_iter_lifetime mut self) -> #iter_mut_name #iter_types {
            #iter_mut_name(self._store.iter_mut())
        }
    }
}

// Build the final output using quasi-quoting
#[allow(clippy::too_many_arguments)]
pub(crate) fn generate_expanded(
    extra_attrs: &ExtraAttributes,
    generics: &Generics,
    map_name: &proc_macro2::Ident,
    element_name: &proc_macro2::Ident,
    element_vis: &Visibility,
    entries_for_insert: impl Iterator<Item = proc_macro2::TokenStream>,
    inserts_for_entries: impl Iterator<Item = proc_macro2::TokenStream>,
    accessors: impl Iterator<Item = proc_macro2::TokenStream>,
    iterators_ordering: impl Iterator<Item = proc_macro2::TokenStream>,
    iterators_filtering: impl Iterator<Item = proc_macro2::TokenStream>,
    clears: impl Iterator<Item = proc_macro2::TokenStream>,
    lookup_table_fields: impl Iterator<Item = proc_macro2::TokenStream>,
    lookup_table_fields_init: impl Iterator<Item = proc_macro2::TokenStream>,
    lookup_table_fields_default: impl Iterator<Item = proc_macro2::TokenStream>,
    lookup_table_fields_shrink: impl Iterator<Item = proc_macro2::TokenStream>,
    lookup_table_fields_reserve: impl Iterator<Item = proc_macro2::TokenStream>,
    iter_mut_method: &proc_macro2::TokenStream,
    iter_mut: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
    let derives = &extra_attrs.derives;
    let (impls, types, where_clause) = generics.split_for_impl();

    let foreign_iter_type = Ident::new("__ForeignIter", proc_macro2::Span::call_site());

    let mut generics_with_iterator_lifetime;

    let impls_with_iterator_lifetime = {
        generics_with_iterator_lifetime = generics.clone();
        generics_with_iterator_lifetime
            .params
            .push(parse_quote!('__mim_iter_lifetime));
        let (impls_with_iterator_lifetime, _, _) = generics_with_iterator_lifetime.split_for_impl();
        impls_with_iterator_lifetime
    };

    quote! {
        #(#[#derives])*
        #element_vis struct #map_name #impls {
            _store: ::multi_index_map::slab::Slab<#element_name #types>,
            #(#lookup_table_fields)*
        }

        impl #impls Default for #map_name #types #where_clause {
            fn default() -> Self {
                Self {
                    _store: ::multi_index_map::slab::Slab::default(),
                    #(#lookup_table_fields_default)*
                }
            }
        }

        impl #impls #map_name #types #where_clause {
            #element_vis fn with_capacity(n: usize) -> Self {
                Self {
                    _store: ::multi_index_map::slab::Slab::with_capacity(n),
                    #(#lookup_table_fields_init)*
                }
            }

            #element_vis fn capacity(&self) -> usize {
                self._store.capacity()
            }

            #element_vis fn len(&self) -> usize {
                self._store.len()
            }

            #element_vis fn is_empty(&self) -> bool {
                self._store.is_empty()
            }

            // reserving is slow. users are in control of when to reserve
            #element_vis fn reserve(&mut self, additional: usize) {
                self._store.reserve(additional);
                #(#lookup_table_fields_reserve)*
            }

            // shrinking is slow. users are in control of when to shrink
            #element_vis fn shrink_to_fit(&mut self) {
                self._store.shrink_to_fit();
                #(#lookup_table_fields_shrink)*
            }

            #element_vis fn try_insert(&mut self, elem: #element_name #types) -> Result<&#element_name #types, ::multi_index_map::UniquenessError<#element_name #types>> {
                let store_entry = self._store.vacant_entry();
                let idx = store_entry.key();

                #(#entries_for_insert)*
                #(#inserts_for_entries)*

                let elem = store_entry.insert(elem);

                Ok(elem)
            }

            #element_vis fn insert(&mut self, elem: #element_name #types) -> &#element_name #types {
                self.try_insert(elem).expect("Unable to insert element")
            }

            #element_vis fn clear(&mut self) {
                self._store.clear();
                #(#clears)*
            }

            // Allow iteration directly over the backing storage
            #element_vis fn iter(&self) -> ::multi_index_map::slab::Iter<#element_name #types> {
                self._store.iter()
            }

            #iter_mut_method

            #(#accessors)*
        }

        #iter_mut

        impl #impls_with_iterator_lifetime IntoIterator for &'__mim_iter_lifetime #map_name #types {
            type Item = (usize, &'__mim_iter_lifetime #element_name #types);
            type IntoIter = ::multi_index_map::slab::Iter<'__mim_iter_lifetime, #element_name #types>;
            fn into_iter(self) -> Self::IntoIter {
                self.iter()
            }
        }

        /// Build a #map_name from any IntoIterator of elements.
        /// Among any sets of duplicate elements, "duplicate" referring to any unique index or indices,
        /// the _first_ such element silently wins the conflict,
        /// in contrast to [`std::collections::HashMap`] or [`std::collections::BTreeMap`]
        /// who silently keep the _last_ duplicate elements.
        impl #impls FromIterator<#element_name #types> for #map_name #types #where_clause {
            fn from_iter<#foreign_iter_type: IntoIterator<Item = #element_name #types>>(iter: #foreign_iter_type) -> Self {
                let mut iter = iter.into_iter();
                let mut this = Self::with_capacity(iter.size_hint().0);
                iter.for_each(|item| {
                    let _ = this.try_insert(item);
                });
                this
            }
        }

        #(#iterators_ordering)*
        #(#iterators_filtering)*

    }
}
