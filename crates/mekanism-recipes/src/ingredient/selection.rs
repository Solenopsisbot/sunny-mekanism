// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The resources one ingredient accepts, read from NeoForge's ingredient JSON.
//!
//! An ingredient's JSON is a resource (`"minecraft:clay"`), a tag (`"#c:ingots/tin"`), a list of
//! either, or one of NeoForge's four shapes: `neoforge:or` (`values`, any child),
//! `neoforge:compound` (`ingredients`, any child), `neoforge:intersection` (`children`, every
//! child) and `neoforge:difference` (`base` without `subtracted`). Vanilla's own `{"item": …}`
//! and `{"tag": …}` objects read the same way. Mekanism's datagen writes all of them — plain ids
//! in most recipes, `#c:`/`#mekanism:` tags for common ones, `neoforge:or` for a coal-or-charcoal
//! input, `neoforge:intersection` and `neoforge:difference` for the dyed-carpet inputs
//! (`pigment_extracting/carpet/*.json`, `painting/carpet/*.json`).
//!
//! `Selection` keeps that shape rather than flattening it, because `difference` and
//! `intersection` are not expressible as a plain member list. Matching then needs no registry:
//! every tag is resolved here, once, so a recipe's [`InputIngredient`](crate::InputIngredient)
//! answers a stack on its own. A tag the lookup does not know is kept as a name in the
//! ingredient's `missing tags` (Java's `logMissingTags`), and accepts nothing.
//!
//! Mekanism's own chemical ingredient kinds read the same way: `mekanism:compound`,
//! `mekanism:intersection` and `mekanism:difference` are the union, intersection and difference
//! shapes, and `mekanism:custom_display` is its base with a slot display on top (the display is
//! package B6's, so the port reads the base).
//!
//! `neoforge:block_tag` and component-patch ingredients are refused: no Mekanism recipe file
//! carries one, and neither is representable as a resource set
//! ([`docs/gaps/port-b5b.md`]).

use crate::json::{self, RecipeJsonError};
use mod_api::serde_json::Value;

/// The resources an ingredient accepts, in the shape its JSON named them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection<R> {
    /// One resource.
    One(R),
    /// Any of the children (`neoforge:or`, `neoforge:compound`, a JSON list).
    Any(Vec<Selection<R>>),
    /// Every child (`neoforge:intersection`).
    All(Vec<Selection<R>>),
    /// The base, without the subtracted (`neoforge:difference`).
    Difference(Box<Selection<R>>, Box<Selection<R>>),
}

impl<R: Clone + PartialEq> Selection<R> {
    /// Whether `resource` is one of the accepted resources.
    pub fn contains(&self, resource: &R) -> bool {
        match self {
            Self::One(one) => one == resource,
            Self::Any(children) => children.iter().any(|child| child.contains(resource)),
            Self::All(children) => {
                !children.is_empty() && children.iter().all(|child| child.contains(resource))
            }
            Self::Difference(base, subtracted) => {
                base.contains(resource) && !subtracted.contains(resource)
            }
        }
    }

    /// Enumerates every accepted resource once, in deterministic first-seen order: union for
    /// `Any`, intersection for `All`, and `base \ subtracted` for `Difference`.
    pub fn enumerate(&self) -> Vec<R> {
        match self {
            Self::One(one) => vec![one.clone()],
            Self::Any(children) => {
                let mut resources = Vec::new();
                for child in children {
                    for resource in child.enumerate() {
                        if !resources.contains(&resource) {
                            resources.push(resource);
                        }
                    }
                }
                resources
            }
            Self::All(children) => {
                let mut children = children.iter();
                let Some(first) = children.next() else {
                    return Vec::new();
                };
                let mut resources = first.enumerate();
                for child in children {
                    resources.retain(|resource| child.contains(resource));
                }
                resources
            }
            Self::Difference(base, subtracted) => base
                .enumerate()
                .into_iter()
                .filter(|resource| !subtracted.contains(resource))
                .collect(),
        }
    }

    /// Whether it accepts no resource at all: an empty list, an unresolved/empty tag, a disjoint
    /// intersection, or a difference whose base is fully subtracted. This is Java's
    /// `hasNoMatchingInstances`, which makes a recipe unplaceable and unmatchable.
    pub fn accepts_nothing(&self) -> bool {
        self.enumerate().is_empty()
    }
}

/// One registry an ingredient's JSON is read against: how an id resolves and how its `#tag`
/// does.
pub trait IngredientRegistry {
    /// What an id or tag member is.
    type Resource: Clone + PartialEq;

    /// The registry's name, for refusal messages ("item", "fluid", "chemical").
    const KIND: &'static str;

    /// The resource `id` names, `None` when the registry does not know it.
    fn resource(&self, id: &str) -> Option<Self::Resource>;

    /// The members of tag `name` (the text after `#`), `None` when the tag is not bound.
    fn tag(&self, name: &str) -> Option<Vec<Self::Resource>>;
}

/// Reads an ingredient's JSON into a [`Selection`], appending to `missing` the name of every tag
/// that resolved to nothing.
///
/// `field` is the recipe field the ingredient came from, for the refusal; `registry` resolves
/// ids and tags. A tag the registry answers with an empty list is bound-but-empty, which vanilla
/// treats as an empty ingredient and Mekanism logs, so it is reported in `missing` too.
pub fn parse<R: IngredientRegistry>(
    value: &Value,
    field: &'static str,
    registry: &R,
    missing: &mut Vec<String>,
) -> Result<Selection<R::Resource>, RecipeJsonError> {
    let unsupported = |detail: String| RecipeJsonError::invalid(field, detail);
    match value {
        Value::String(text) => {
            if let Some(tag) = text.strip_prefix('#') {
                let members = registry.tag(tag).unwrap_or_default();
                if members.is_empty() {
                    missing.push(format!("#{tag}"));
                }
                Ok(Selection::Any(
                    members.into_iter().map(Selection::One).collect(),
                ))
            } else {
                registry.resource(text).map(Selection::One).ok_or_else(|| {
                    unsupported(format!(
                        "unknown {} `{text}` (a {} ingredient names an id or a `#tag`)",
                        R::KIND,
                        R::KIND
                    ))
                })
            }
        }
        Value::Array(entries) => {
            if entries.is_empty() {
                return Err(unsupported(format!(
                    "expected at least one {} ingredient in list",
                    R::KIND
                )));
            }
            Ok(Selection::Any(
                entries
                    .iter()
                    .map(|entry| parse(entry, field, registry, missing))
                    .collect::<Result<_, _>>()?,
            ))
        }
        Value::Object(object) => {
            if let Some(kind) = object
                .get("type")
                .or_else(|| object.get("neoforge:ingredient_type"))
                .and_then(Value::as_str)
            {
                return parse_shape(object, kind, field, registry, missing);
            }
            // Vanilla's two simple forms, which NeoForge's item/fluid codecs also read;
            // `SimpleChemicalIngredient.CODEC` explicitly rejects map syntax.
            if R::KIND != "chemical" {
                if let Some(item) = object.get("item").and_then(Value::as_str) {
                    return registry
                        .resource(item)
                        .map(Selection::One)
                        .ok_or_else(|| unsupported(format!("unknown {} `{item}`", R::KIND)));
                }
                if let Some(tag) = object.get("tag").and_then(Value::as_str) {
                    let tag = tag.strip_prefix('#').unwrap_or(tag);
                    let members = registry.tag(tag).unwrap_or_default();
                    if members.is_empty() {
                        missing.push(format!("#{tag}"));
                    }
                    return Ok(Selection::Any(
                        members.into_iter().map(Selection::One).collect(),
                    ));
                }
            }
            Err(unsupported(format!(
                "expected a {} id, a `#tag`, a list of them or a neoforge shape",
                R::KIND
            )))
        }
        other => Err(unsupported(format!(
            "expected a {} id, a `#tag`, a list of them or a neoforge shape, found {other}",
            R::KIND
        ))),
    }
}

/// One of NeoForge's shape objects, which names its kind and keeps its children under the field
/// its codec uses.
fn parse_shape<R: IngredientRegistry>(
    object: &mod_api::serde_json::Map<String, Value>,
    kind: &str,
    field: &'static str,
    registry: &R,
    missing: &mut Vec<String>,
) -> Result<Selection<R::Resource>, RecipeJsonError> {
    match kind {
        "neoforge:or" => Ok(Selection::Any(children(
            object,
            &["values"],
            kind,
            field,
            registry,
            missing,
        )?)),
        "neoforge:compound" => Ok(Selection::Any(children(
            object,
            &["ingredients", "children"],
            kind,
            field,
            registry,
            missing,
        )?)),
        "neoforge:intersection" => Ok(Selection::All(children(
            object,
            &["children"],
            kind,
            field,
            registry,
            missing,
        )?)),
        "neoforge:difference" | "mekanism:difference" => {
            difference(object, field, registry, missing)
        }
        // Mekanism's own chemical ingredient kinds (`mekanism.api.recipes.ingredients.chemical`,
        // registered as `mekanism:{single,compound,difference,intersection,custom_display}`;
        // `single` is written without a `type`, as a plain id or `#tag`).
        "mekanism:compound" => Ok(Selection::Any(children(
            object,
            &["children", "ingredients"],
            kind,
            field,
            registry,
            missing,
        )?)),
        "mekanism:intersection" => Ok(Selection::All(children(
            object,
            &["children"],
            kind,
            field,
            registry,
            missing,
        )?)),
        // The display replaces the base's slot display; matching is the base's
        // (`CustomDisplayChemicalIngredient.java:23-26` requires both `base` and `display`).
        "mekanism:custom_display" => {
            let _display = json::required(object, "display")?;
            parse(json::required(object, "base")?, field, registry, missing)
        }
        other => Err(RecipeJsonError::invalid(
            field,
            format!(
                "unsupported ingredient type `{other}` for a {} ingredient",
                R::KIND
            ),
        )),
    }
}

/// The children of a shape, under the first of `names` the object carries (Java's codecs alias
/// two spellings for the compound and intersection kinds).
fn children<R: IngredientRegistry>(
    object: &mod_api::serde_json::Map<String, Value>,
    names: &[&'static str],
    kind: &str,
    field: &'static str,
    registry: &R,
    missing: &mut Vec<String>,
) -> Result<Vec<Selection<R::Resource>>, RecipeJsonError> {
    let Some((name, value)) = names
        .iter()
        .find_map(|name| object.get(*name).map(|v| (*name, v)))
    else {
        return Err(RecipeJsonError::MissingField(names[0]));
    };
    let Value::Array(entries) = value else {
        return Err(RecipeJsonError::invalid(
            field,
            format!("`{kind}` expects `{name}` to be a list, found {value}"),
        ));
    };
    if entries.is_empty() {
        return Err(RecipeJsonError::invalid(
            field,
            format!("`{kind}` requires at least one entry in `{name}`"),
        ));
    }
    entries
        .iter()
        .map(|entry| parse(entry, field, registry, missing))
        .collect()
}

/// A `difference` shape: `base` without `subtracted`.
///
/// Matches `DifferenceChemicalIngredient.java:62-64`: only `base` reports missing tags, so
/// subtracting an absent optional tag does not mark the ingredient as having missing tags.
fn difference<R: IngredientRegistry>(
    object: &mod_api::serde_json::Map<String, Value>,
    field: &'static str,
    registry: &R,
    missing: &mut Vec<String>,
) -> Result<Selection<R::Resource>, RecipeJsonError> {
    let base = parse(json::required(object, "base")?, field, registry, missing)?;
    let mut ignored_subtracted_tags = Vec::new();
    let subtracted = parse(
        json::required(object, "subtracted")?,
        field,
        registry,
        &mut ignored_subtracted_tags,
    )?;
    Ok(Selection::Difference(Box::new(base), Box::new(subtracted)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A registry of two ids and one tag, so a selection can be read without a game.
    struct Ids;

    impl IngredientRegistry for Ids {
        type Resource = &'static str;

        const KIND: &'static str = "test";

        fn resource(&self, id: &str) -> Option<&'static str> {
            match id {
                "test:a" => Some("a"),
                "test:b" => Some("b"),
                "test:c" => Some("c"),
                _ => None,
            }
        }

        fn tag(&self, name: &str) -> Option<Vec<&'static str>> {
            match name {
                "test:some" => Some(vec!["a"]),
                "test:empty" => Some(Vec::new()),
                _ => None,
            }
        }
    }

    fn read(json: &str) -> Result<Selection<&'static str>, RecipeJsonError> {
        let value: Value = mod_api::serde_json::from_str(json).unwrap();
        let mut missing = Vec::new();
        parse(&value, "input", &Ids, &mut missing)
    }

    #[test]
    fn a_plain_id_a_tag_and_a_list_read_the_same_set() {
        assert_eq!(read(r##""test:a""##), Ok(Selection::One("a")));
        assert_eq!(
            read(r##""#test:some""##),
            Ok(Selection::Any(vec![Selection::One("a")]))
        );
        assert_eq!(
            read(r##"["test:a", "#test:some"]"##),
            Ok(Selection::Any(vec![
                Selection::One("a"),
                Selection::Any(vec![Selection::One("a")]),
            ]))
        );
        // Vanilla's two simple objects mean the same.
        assert_eq!(read(r##"{"item":"test:b"}"##), Ok(Selection::One("b")));
        assert_eq!(
            read(r##"{"tag":"test:some"}"##),
            Ok(Selection::Any(vec![Selection::One("a")]))
        );
        assert!(read(r##""test:nope""##).is_err());
        assert!(read(r##"12"##).is_err());
        assert!(read("{}").is_err());
    }

    #[test]
    fn the_neoforge_shapes_keep_their_meaning() {
        // `neoforge:or` over two tags: any child matches (a datagen `chemical_conversion`
        // input's shape).
        let or = read(r##"{"type":"neoforge:or","values":["test:a","test:b"]}"##).unwrap();
        assert!(or.contains(&"a") && or.contains(&"b") && !or.contains(&"c"));
        assert!(!or.accepts_nothing());

        // `neoforge:intersection`: every child must accept it; a plain id can never meet a
        // second distinct one (a datagen `pigment_extracting` carpet input's shape).
        let both = read(
            r##"{"neoforge:ingredient_type":"neoforge:intersection",
                "children":["#test:some","test:a"]}"##,
        )
        .unwrap();
        assert!(both.contains(&"a"));
        assert!(!both.contains(&"b"));
        assert!(!both.contains(&"c"));

        // `neoforge:difference`: the base without the subtracted (a datagen `painting` input).
        let painted = read(
            r##"{"neoforge:ingredient_type":"neoforge:difference",
                "base":["test:a","test:b"],"subtracted":"test:b"}"##,
        )
        .unwrap();
        assert!(painted.contains(&"a"));
        assert!(!painted.contains(&"b"));
        assert!(!painted.contains(&"c"));

        // `neoforge:compound` is a list of ingredients.
        let compound = read(r##"{"type":"neoforge:compound","ingredients":["test:a"]}"##).unwrap();
        assert!(compound.contains(&"a"));

        // A kind the port does not read is refused rather than guessed at.
        assert!(read(r##"{"type":"neoforge:block_tag","tag":"test:some"}"##).is_err());
    }

    #[test]
    fn an_unbound_or_empty_tag_is_named_and_accepts_nothing() {
        let value: Value = mod_api::serde_json::from_str(r##""#test:nope""##).unwrap();
        let mut missing = Vec::new();
        let selection = parse(&value, "input", &Ids, &mut missing).unwrap();
        assert_eq!(missing, vec!["#test:nope".to_owned()]);
        assert!(selection.accepts_nothing());
        assert!(!selection.contains(&"a"));

        let value: Value = mod_api::serde_json::from_str(r##""#test:empty""##).unwrap();
        let mut missing = Vec::new();
        let selection = parse(&value, "input", &Ids, &mut missing).unwrap();
        assert_eq!(missing, vec!["#test:empty".to_owned()]);
        assert!(selection.accepts_nothing());

        // `#test:some` resolves, so it is not reported.
        let value: Value = mod_api::serde_json::from_str(r##""#test:some""##).unwrap();
        let mut missing = Vec::new();
        let selection = parse(&value, "input", &Ids, &mut missing).unwrap();
        assert!(missing.is_empty());
        assert!(!selection.accepts_nothing());
    }
}
