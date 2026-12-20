//! The names a rename inside an item may touch.

use std::collections::BTreeSet;

use syn::visit::Visit;

/// Names a rename may touch: the item's own name and names bound inside the item.
///
/// Limitations, by design of a name-level check: a binding that shadows an outer name used
/// earlier in the item is not told apart from it. Patterns that start with an upper-case
/// letter are taken to be constants or variants, not bindings.
#[derive(Debug, Default)]
pub struct RenameScope {
    pub item_name: Option<String>,
    pub bound: BTreeSet<String>,
}

impl RenameScope {
    /// Parses one item, impl item or trait item. `None` if it does not parse as one.
    pub fn of(src: &str) -> Option<Self> {
        let mut scope = RenameScope::default();
        if let Ok(item) = syn::parse_str::<syn::Item>(src) {
            scope.item_name = item_name(&item);
            scope.visit_item(&item);
        } else if let Ok(item) = syn::parse_str::<syn::ImplItem>(src) {
            scope.item_name = match &item {
                syn::ImplItem::Fn(f) => Some(f.sig.ident.to_string()),
                syn::ImplItem::Const(c) => Some(c.ident.to_string()),
                syn::ImplItem::Type(t) => Some(t.ident.to_string()),
                _ => None,
            };
            scope.visit_impl_item(&item);
        } else if let Ok(item) = syn::parse_str::<syn::TraitItem>(src) {
            scope.item_name = match &item {
                syn::TraitItem::Fn(f) => Some(f.sig.ident.to_string()),
                syn::TraitItem::Const(c) => Some(c.ident.to_string()),
                syn::TraitItem::Type(t) => Some(t.ident.to_string()),
                _ => None,
            };
            scope.visit_trait_item(&item);
        } else {
            return None;
        }
        Some(scope)
    }

    pub(super) fn allows(&self, name: &str) -> bool {
        self.item_name.as_deref() == Some(name) || self.bound.contains(name)
    }
}

pub(super) fn item_name(item: &syn::Item) -> Option<String> {
    use syn::Item::*;
    let id = match item {
        Const(i) => &i.ident,
        Enum(i) => &i.ident,
        Fn(i) => &i.sig.ident,
        Macro(i) => i.ident.as_ref()?,
        Mod(i) => &i.ident,
        Static(i) => &i.ident,
        Struct(i) => &i.ident,
        Trait(i) => &i.ident,
        Type(i) => &i.ident,
        Union(i) => &i.ident,
        _ => return None,
    };
    Some(id.to_string())
}

impl<'ast> Visit<'ast> for RenameScope {
    fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
        let name = p.ident.to_string();
        if !name.starts_with(|c: char| c.is_uppercase()) {
            self.bound.insert(name);
        }
        syn::visit::visit_pat_ident(self, p);
    }

    fn visit_generic_param(&mut self, g: &'ast syn::GenericParam) {
        match g {
            syn::GenericParam::Type(t) => self.bound.insert(t.ident.to_string()),
            syn::GenericParam::Const(c) => self.bound.insert(c.ident.to_string()),
            syn::GenericParam::Lifetime(l) => self.bound.insert(format!("'{}", l.lifetime.ident)),
        };
        syn::visit::visit_generic_param(self, g);
    }

    fn visit_label(&mut self, l: &'ast syn::Label) {
        self.bound.insert(format!("'{}", l.name.ident));
        syn::visit::visit_label(self, l);
    }
}
