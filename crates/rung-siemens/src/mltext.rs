//! Titles and comments from the two multilingual text forms in SimaticML.
//!
//! Blocks and networks carry `MultilingualText` objects with one
//! `MultilingualTextItem` per project language. Interface members carry
//! `Comment > MultiLanguageText Lang="..."`. The model has room for one text,
//! so one language is picked: the workspace language when it is known, then
//! `en-US`, then the first language that has any text.

use crate::xmlutil::{child, child_text, children_named, elements, local, text_of, XNode};

/// Picks one text out of `(culture, text)` pairs. Text made only of white
/// space counts as absent.
pub(crate) fn pick(items: &[(String, String)], preferred: Option<&str>) -> Option<String> {
    let by_culture = |wanted: &str| {
        items
            .iter()
            .find(|(culture, text)| culture.eq_ignore_ascii_case(wanted) && !text.trim().is_empty())
    };
    let chosen = preferred
        .and_then(by_culture)
        .or_else(|| by_culture("en-US"))
        .or_else(|| items.iter().find(|(_, text)| !text.trim().is_empty()));
    chosen.map(|(_, text)| text.clone())
}

/// The text of the `MultilingualText` object with this `CompositionName`
/// (`Title` or `Comment`) in an `ObjectList`.
pub(crate) fn object_text(
    object_list: Option<XNode<'_, '_>>,
    composition: &str,
    preferred: Option<&str>,
) -> Option<String> {
    let list = object_list?;
    let object = elements(list).find(|node| {
        local(*node) == "MultilingualText" && node.attribute("CompositionName") == Some(composition)
    })?;
    let items_list = child(object, "ObjectList")?;
    let mut items = Vec::new();
    for item in children_named(items_list, "MultilingualTextItem") {
        let Some(attributes) = child(item, "AttributeList") else {
            continue;
        };
        let culture = child_text(attributes, "Culture").unwrap_or_default();
        let text = child_text(attributes, "Text").unwrap_or_default();
        items.push((culture, text));
    }
    pick(&items, preferred)
}

/// The text of a `Comment` element holding `MultiLanguageText` children, as
/// interface members and array elements carry.
pub(crate) fn comment_text(owner: XNode<'_, '_>, preferred: Option<&str>) -> Option<String> {
    let comment = child(owner, "Comment")?;
    let items: Vec<(String, String)> = children_named(comment, "MultiLanguageText")
        .map(|node| {
            (
                node.attribute("Lang").unwrap_or("").to_string(),
                text_of(node),
            )
        })
        .collect();
    pick(&items, preferred)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(c, t)| (c.to_string(), t.to_string()))
            .collect()
    }

    #[test]
    fn preferred_language_wins_then_english_then_first() {
        let all = items(&[
            ("de-DE", "Motor"),
            ("en-US", "Motor EN"),
            ("fr-FR", "Moteur"),
        ]);
        assert_eq!(pick(&all, Some("fr-FR")).as_deref(), Some("Moteur"));
        assert_eq!(pick(&all, Some("it-IT")).as_deref(), Some("Motor EN"));
        assert_eq!(pick(&all, None).as_deref(), Some("Motor EN"));
        let no_english = items(&[("de-DE", " "), ("zh-CN", "电机")]);
        assert_eq!(pick(&no_english, None).as_deref(), Some("电机"));
        assert_eq!(pick(&items(&[("en-US", "  ")]), None), None);
        assert_eq!(pick(&[], Some("en-US")), None);
    }
}
