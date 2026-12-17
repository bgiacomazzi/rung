//! The type model a project file carries, and the storage layout that
//! follows from it.
//!
//! A project file describes its own object types: one or more system
//! objects hold a compressed XML document (`MetaInfo`) that declares every
//! object type, attribute set, structure, array and enumeration, with ids.
//! Ids differ between TIA Portal versions, so everything is looked up by
//! name.

use rung_safe::xml::{self, roxmltree::Node, XmlLimits};
use std::collections::HashMap;

/// Most types one model may declare. Real files declare under 3,000.
const MAX_TYPES: usize = 200_000;
/// Deepest chain of base types followed.
const MAX_BASE_DEPTH: usize = 64;
/// Most types visited while listing the bases of one type.
const MAX_BASE_VISITS: usize = 20_000;

/// How one stored value is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    /// One byte, 0 or 1.
    Bool,
    /// Unsigned integer of the given number of bytes.
    Unsigned(u8),
    /// Signed integer of the given number of bytes.
    Signed(u8),
    /// 32-bit float.
    Float,
    /// 64-bit float.
    Double,
    /// A point in time: 8 bytes.
    DateTime,
    /// 16 bytes.
    Guid,
    /// Offset to a length-prefixed UTF-8 string.
    String,
    /// Offset to a blob (`pe:BlobT`, `pe:XmlT`).
    Blob,
    /// Offset to a map (`pe:MapT`). Not decoded.
    Map,
    /// Offset to a text in several languages.
    Text,
    /// A value of the enumeration at this index of the model.
    Enumeration(usize),
    /// Offset to a structure or an array. Not decoded.
    Nested,
}

impl FieldType {
    /// Bytes the value takes in the fixed part of a segment.
    pub fn size(self) -> usize {
        match self {
            FieldType::Bool => 1,
            FieldType::Unsigned(n) | FieldType::Signed(n) => usize::from(n),
            FieldType::Float => 4,
            FieldType::Double | FieldType::DateTime => 8,
            FieldType::Guid => 16,
            // An enumeration has the size of its base; `Field::size` holds it.
            FieldType::String
            | FieldType::Blob
            | FieldType::Map
            | FieldType::Text
            | FieldType::Nested
            | FieldType::Enumeration(_) => 4,
        }
    }
}

fn basic(name: &str) -> Option<FieldType> {
    Some(match name {
        "xs:boolean" => FieldType::Bool,
        "xs:unsignedByte" => FieldType::Unsigned(1),
        "xs:byte" => FieldType::Signed(1),
        "pe:CharT" | "xs:ushort" | "xs:unsignedShort" => FieldType::Unsigned(2),
        "xs:short" => FieldType::Signed(2),
        "xs:int" => FieldType::Signed(4),
        "xs:uint" | "xs:unsignedInt" | "xs:decimal" => FieldType::Unsigned(4),
        "xs:long" => FieldType::Signed(8),
        "xs:ulong" | "xs:unsignedLong" => FieldType::Unsigned(8),
        "xs:float" => FieldType::Float,
        "xs:double" => FieldType::Double,
        "xs:dateTime" => FieldType::DateTime,
        "pe:GuidT" => FieldType::Guid,
        "xs:string" => FieldType::String,
        "pe:BlobT" | "pe:XmlT" => FieldType::Blob,
        "pe:MapT" => FieldType::Map,
        "pe:CoreTextAttributeT" => FieldType::Text,
        _ => return None,
    })
}

#[derive(Debug)]
struct Attribute {
    name: String,
    type_name: String,
    constant: bool,
    intrinsic: bool,
}

#[derive(Debug)]
struct Implements {
    set: String,
    /// Attributes this type restates as constant or not.
    constant: Vec<(String, bool)>,
}

#[derive(Debug)]
enum Kind {
    Enumeration {
        base: String,
        constants: Vec<(String, i64)>,
    },
    AttributeSet {
        attributes: Vec<Attribute>,
    },
    ObjectType {
        bases: Vec<String>,
        implements: Vec<Implements>,
    },
    /// A structure or an array: stored behind an offset, not decoded.
    Nested,
}

#[derive(Debug)]
struct Def {
    namespace: String,
    name: String,
    kind: Kind,
}

/// One stored attribute of an attribute set.
#[derive(Debug, Clone)]
pub struct Field {
    /// Attribute name.
    pub name: String,
    /// How it is stored.
    pub ty: FieldType,
    /// Offset in the segment, counted from its length field.
    pub offset: usize,
    /// Bytes it takes there.
    pub size: usize,
}

/// The stored attributes of one attribute set of one object type.
#[derive(Debug, Clone)]
pub struct SetLayout {
    /// Name without namespace, such as `ICoreAttributes`.
    pub name: String,
    /// Fields in storage order.
    pub fields: Vec<Field>,
    /// False when an attribute's type is not known to the model: fields
    /// after it cannot be placed and are left out.
    pub complete: bool,
}

/// How objects of one type are stored.
#[derive(Debug, Clone)]
pub struct ObjectLayout {
    /// Type name without namespace.
    pub name: String,
    /// Names without namespace of the type and every base, for "is a" tests.
    pub lineage: Vec<String>,
    /// One per attribute set, in slot order (sorted by qualified name).
    pub sets: Vec<SetLayout>,
}

impl ObjectLayout {
    /// True when the type is, or derives from, the named type.
    pub fn is_a(&self, name: &str) -> bool {
        self.lineage.iter().any(|base| base == name)
    }

    /// Index of an attribute set by its name without namespace.
    pub fn set(&self, name: &str) -> Option<usize> {
        self.sets.iter().position(|set| set.name == name)
    }
}

/// The type model of one file.
#[derive(Debug, Default)]
pub struct TypeModel {
    defs: Vec<Def>,
    by_id: HashMap<u32, usize>,
    by_name: HashMap<String, usize>,
    by_short: HashMap<String, Vec<usize>>,
    relations: HashMap<u32, String>,
}

fn hex_id(text: Option<&str>) -> Option<u32> {
    let text = text?.trim();
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))?;
    u32::from_str_radix(digits, 16).ok()
}

fn number(text: &str) -> Option<i64> {
    let text = text.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(digits) => i64::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    }
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

impl TypeModel {
    /// Adds the declarations of one `MetaInfo` document. A later document
    /// replaces a type of the same name.
    pub fn add_document(&mut self, text: &str) -> Result<(), String> {
        let document =
            xml::parse(text, &XmlLimits::default()).map_err(|error| error.to_string())?;
        let root = document.root_element();
        if root.tag_name().name() != "MetaInfo" {
            return Err(format!(
                "the type model's root element is `{}`",
                root.tag_name().name()
            ));
        }
        for package in children(root, "Package") {
            for namespace in children(package, "Namespace") {
                let namespace_name = namespace.attribute("name").unwrap_or("");
                for item in namespace.children().filter(Node::is_element) {
                    self.add_item(namespace_name, item)?;
                }
            }
        }
        Ok(())
    }

    fn add_item(&mut self, namespace: &str, item: Node<'_, '_>) -> Result<(), String> {
        let Some(name) = item.attribute("name") else {
            return Ok(());
        };
        let kind = match item.tag_name().name() {
            "Enumeration" => Kind::Enumeration {
                base: item.attribute("base").unwrap_or("xs:int").to_string(),
                constants: children(item, "Constant")
                    .filter_map(|c| {
                        Some((
                            c.attribute("name")?.to_string(),
                            number(c.attribute("value")?)?,
                        ))
                    })
                    .collect(),
            },
            "AttributeSet" => Kind::AttributeSet {
                attributes: children(item, "Attribute")
                    .filter_map(|a| {
                        Some(Attribute {
                            name: a.attribute("name")?.to_string(),
                            type_name: a.attribute("type").unwrap_or("").to_string(),
                            constant: a.attribute("constant") == Some("true"),
                            intrinsic: a.attribute("intrinsic") == Some("true"),
                        })
                    })
                    .collect(),
            },
            "ObjectType" => {
                for relation in children(item, "Relation") {
                    let relation_name = relation.attribute("name").unwrap_or("");
                    if let Some(id) = hex_id(relation.attribute("id")) {
                        self.relations.insert(id, relation_name.to_string());
                    }
                    for inverse in children(relation, "Inverse") {
                        if let (Some(id), Some(inverse_name)) =
                            (hex_id(inverse.attribute("id")), inverse.attribute("name"))
                        {
                            self.relations.insert(id, inverse_name.to_string());
                        }
                    }
                }
                Kind::ObjectType {
                    bases: children(item, "Base")
                        .filter_map(|b| b.attribute("ref").map(str::to_string))
                        .collect(),
                    implements: children(item, "Implements")
                        .filter_map(|i| {
                            Some(Implements {
                                set: i.attribute("ref")?.to_string(),
                                constant: children(i, "Attribute")
                                    .filter_map(|a| {
                                        Some((
                                            a.attribute("name")?.to_string(),
                                            a.attribute("constant")? == "true",
                                        ))
                                    })
                                    .collect(),
                            })
                        })
                        .collect(),
                }
            }
            "Structure" | "Array" => Kind::Nested,
            _ => return Ok(()),
        };
        if self.defs.len() >= MAX_TYPES {
            return Err(format!(
                "the type model declares more than {MAX_TYPES} types"
            ));
        }
        let index = self.defs.len();
        self.defs.push(Def {
            namespace: namespace.to_string(),
            name: name.to_string(),
            kind,
        });
        if let Some(id) = hex_id(item.attribute("id")) {
            self.by_id.insert(id, index);
        }
        self.by_name.insert(format!("{namespace}.{name}"), index);
        self.by_short
            .entry(name.to_string())
            .or_default()
            .push(index);
        Ok(())
    }

    /// Number of types declared.
    pub fn len(&self) -> usize {
        self.defs.len()
    }

    /// True when nothing is declared.
    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// The name of a relation by its id.
    pub fn relation(&self, id: u32) -> Option<&str> {
        self.relations.get(&id).map(String::as_str)
    }

    /// The name without namespace of the type with this id.
    pub fn type_name(&self, id: u32) -> Option<&str> {
        self.by_id
            .get(&id)
            .map(|index| self.defs[*index].name.as_str())
    }

    /// The constant of an enumeration with this value.
    pub fn enum_name(&self, enumeration: usize, value: i64) -> Option<&str> {
        match &self.defs.get(enumeration)?.kind {
            Kind::Enumeration { constants, .. } => constants
                .iter()
                .find(|(_, v)| *v == value)
                .map(|(name, _)| name.as_str()),
            _ => None,
        }
    }

    /// A reference as written in the model: qualified, or relative to the
    /// namespace it is written in or to one above it, or a bare name that
    /// only one type has.
    fn resolve(&self, reference: &str, namespace: &str) -> Option<usize> {
        if let Some(index) = self
            .by_name
            .get(&format!("{namespace}.{reference}"))
            .or_else(|| self.by_name.get(reference))
        {
            return Some(*index);
        }
        let mut outer = namespace;
        while let Some((parent, _)) = outer.rsplit_once('.') {
            if let Some(index) = self.by_name.get(&format!("{parent}.{reference}")) {
                return Some(*index);
            }
            outer = parent;
        }
        let short = reference.rsplit('.').next().unwrap_or(reference);
        match self.by_short.get(short).map(Vec::as_slice) {
            Some([only]) => Some(*only),
            _ => None,
        }
    }

    /// The type and its bases depth first, bases in declared order; where a
    /// type appears more than once only its last position is kept, so a base
    /// comes after every type that derives from it.
    fn lineage(&self, start: usize) -> Vec<usize> {
        let mut walked = Vec::new();
        let mut stack = vec![(start, 0usize)];
        while let Some((index, depth)) = stack.pop() {
            if walked.len() >= MAX_BASE_VISITS {
                break;
            }
            walked.push(index);
            let def = &self.defs[index];
            if let (Kind::ObjectType { bases, .. }, true) = (&def.kind, depth < MAX_BASE_DEPTH) {
                // Pushed in reverse so the first base is walked first.
                for base in bases.iter().rev() {
                    if let Some(resolved) = self.resolve(base, &def.namespace) {
                        stack.push((resolved, depth + 1));
                    }
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut kept: Vec<usize> = walked
            .into_iter()
            .rev()
            .filter(|index| seen.insert(*index))
            .collect();
        kept.reverse();
        kept
    }

    fn field_type(&self, type_name: &str, namespace: &str) -> Option<Option<FieldType>> {
        if let Some(ty) = basic(type_name) {
            return Some(Some(ty));
        }
        let index = self.resolve(type_name, namespace)?;
        Some(match &self.defs[index].kind {
            Kind::Enumeration { .. } => Some(FieldType::Enumeration(index)),
            Kind::Nested => Some(FieldType::Nested),
            // An attribute whose type is an object type is a relation and
            // takes no room in the segment.
            Kind::ObjectType { .. } => None,
            Kind::AttributeSet { .. } => return None,
        })
    }

    fn enum_size(&self, index: usize) -> usize {
        match &self.defs[index].kind {
            Kind::Enumeration { base, .. } => basic(base).map_or(4, FieldType::size),
            _ => 4,
        }
    }

    /// The storage layout of the object type with this id, when the model
    /// declares it.
    pub fn layout(&self, type_id: u32) -> Option<ObjectLayout> {
        let start = *self.by_id.get(&type_id)?;
        if !matches!(self.defs[start].kind, Kind::ObjectType { .. }) {
            return None;
        }
        let lineage = self.lineage(start);

        // Every attribute set any type of the lineage implements, by qualified name.
        let mut sets: Vec<(String, usize)> = Vec::new();
        for &index in &lineage {
            let def = &self.defs[index];
            let Kind::ObjectType { implements, .. } = &def.kind else {
                continue;
            };
            for implemented in implements {
                let Some(set) = self.resolve(&implemented.set, &def.namespace) else {
                    continue;
                };
                if !matches!(self.defs[set].kind, Kind::AttributeSet { .. }) {
                    continue;
                }
                let qualified = format!("{}.{}", self.defs[set].namespace, self.defs[set].name);
                if !sets.iter().any(|(_, known)| *known == set) {
                    sets.push((qualified, set));
                }
            }
        }
        sets.sort();

        let layouts = sets
            .iter()
            .map(|(_, set)| {
                let set_def = &self.defs[*set];
                let Kind::AttributeSet { attributes } = &set_def.kind else {
                    unreachable!("filtered above")
                };
                let mut fields = Vec::new();
                let mut offset = 4;
                let mut complete = true;
                for attribute in attributes {
                    if attribute.intrinsic || self.is_constant(&lineage, *set, attribute) {
                        continue;
                    }
                    match self.field_type(&attribute.type_name, &set_def.namespace) {
                        Some(Some(ty)) => {
                            let size = match ty {
                                FieldType::Enumeration(index) => self.enum_size(index),
                                other => other.size(),
                            };
                            fields.push(Field {
                                name: attribute.name.clone(),
                                ty,
                                offset,
                                size,
                            });
                            offset += size;
                        }
                        Some(None) => {}
                        None => {
                            complete = false;
                            break;
                        }
                    }
                }
                SetLayout {
                    name: set_def.name.clone(),
                    fields,
                    complete,
                }
            })
            .collect();
        Some(ObjectLayout {
            name: self.defs[start].name.clone(),
            lineage: lineage
                .iter()
                .map(|index| self.defs[*index].name.clone())
                .collect(),
            sets: layouts,
        })
    }

    /// Whether an attribute is constant for a type: the first type of the
    /// lineage that restates it decides; otherwise the set's own statement.
    fn is_constant(&self, lineage: &[usize], set: usize, attribute: &Attribute) -> bool {
        for &index in lineage {
            let def = &self.defs[index];
            let Kind::ObjectType { implements, .. } = &def.kind else {
                continue;
            };
            for implemented in implements {
                let stated = implemented
                    .constant
                    .iter()
                    .find(|(name, _)| *name == attribute.name);
                if let Some((_, constant)) = stated {
                    if self.resolve(&implemented.set, &def.namespace) == Some(set) {
                        return *constant;
                    }
                }
            }
        }
        attribute.constant
    }
}

#[doc(hidden)]
pub(crate) mod testmodel {
    //! A small type model written for the tests. It follows the shape of a
    //! real one; none of it is copied from a project file.

    /// Declares `Base` and `Thing` (id 0x1001) with two attribute sets and
    /// a relation, and `Folder` (id 0x1002).
    pub(crate) const MODEL: &str = r#"<MetaInfo xmlns="http://www.siemens.com/Automation/2004/04/ObjectFrame/Meta">
  <Package name="Test" id="0x1">
    <Namespace name="Test.Core">
      <Enumeration name="Colour" id="0x5001" base="xs:short">
        <Constant name="Red" value="1" /><Constant name="Green" value="2" />
      </Enumeration>
      <Structure name="Pair" id="0x6001"><Element name="A" type="xs:int" /></Structure>
      <AttributeSet name="ICore" id="0x3001" persistent="true">
        <Attribute name="Hidden" id="0" type="xs:int" constant="true" />
        <Attribute name="Name" id="1" type="xs:string" />
        <Attribute name="IsLive" id="2" type="xs:boolean" intrinsic="true" />
        <Attribute name="Owner" id="3" type="Base" />
        <Attribute name="Count" id="4" type="xs:int" />
      </AttributeSet>
      <AttributeSet name="IZebra" id="0x3002" persistent="true">
        <Attribute name="Colour" id="0" type="Colour" />
        <Attribute name="Data" id="1" type="pe:BlobT" />
        <Attribute name="Title" id="2" type="pe:CoreTextAttributeT" />
        <Attribute name="Pair" id="3" type="Pair" />
        <Attribute name="Stamp" id="4" type="xs:dateTime" />
      </AttributeSet>
      <ObjectType name="Base" id="0x1000">
        <Implements ref="Test.Core.ICore" />
        <Relation name="Parent" id="0x2001" cardinality="1"><Target ref="Base" /></Relation>
        <Relation name="Items" id="0x2002" cardinality="*">
          <Target ref="Base" /><Inverse name="Holder" id="0x2003" cardinality="1" />
        </Relation>
      </ObjectType>
      <ObjectType name="Thing" id="0x1001">
        <Base ref="Base" />
        <Implements ref="ICore"><Attribute name="Hidden" constant="false" /></Implements>
        <Implements ref="IZebra" />
      </ObjectType>
      <ObjectType name="Folder" id="0x1002"><Base ref="Test.Core.Base" /></ObjectType>
    </Namespace>
  </Package>
</MetaInfo>"#;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> TypeModel {
        let mut model = TypeModel::default();
        model.add_document(testmodel::MODEL).unwrap();
        model
    }

    #[test]
    fn sets_are_in_name_order_and_fields_in_declared_order() {
        let layout = model().layout(0x1001).unwrap();
        assert_eq!(layout.name, "Thing");
        assert!(layout.is_a("Base") && layout.is_a("Thing") && !layout.is_a("Folder"));
        let names: Vec<&str> = layout.sets.iter().map(|set| set.name.as_str()).collect();
        assert_eq!(names, ["ICore", "IZebra"]);
        let fields: Vec<(&str, usize)> = layout.sets[0]
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.offset))
            .collect();
        // `Hidden` is restated as not constant by Thing; `IsLive` is
        // intrinsic and `Owner` is a relation: neither takes room.
        assert_eq!(fields, [("Hidden", 4), ("Name", 8), ("Count", 12)]);
        let zebra: Vec<(&str, usize)> = layout.sets[1]
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.offset))
            .collect();
        assert_eq!(
            zebra,
            [
                ("Colour", 4),
                ("Data", 6),
                ("Title", 10),
                ("Pair", 14),
                ("Stamp", 18)
            ]
        );
    }

    #[test]
    fn a_base_states_constant_for_itself() {
        let layout = model().layout(0x1002).unwrap();
        let fields: Vec<&str> = layout.sets[0]
            .fields
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        assert_eq!(fields, ["Name", "Count"]);
    }

    #[test]
    fn relations_and_enumerations_by_id() {
        let model = model();
        assert_eq!(model.relation(0x2001), Some("Parent"));
        assert_eq!(model.relation(0x2003), Some("Holder"));
        assert_eq!(model.relation(0x9999), None);
        let layout = model.layout(0x1001).unwrap();
        let FieldType::Enumeration(index) = layout.sets[1].fields[0].ty else {
            panic!("not an enumeration")
        };
        assert_eq!(model.enum_name(index, 2), Some("Green"));
        assert_eq!(model.enum_name(index, 7), None);
        assert!(model.layout(0x5001).is_none());
        assert!(model.layout(0x4444).is_none());
    }

    #[test]
    fn a_base_cycle_ends() {
        let mut model = TypeModel::default();
        model
            .add_document(
                r#"<MetaInfo><Package name="P"><Namespace name="N">
                <ObjectType name="A" id="0x1"><Base ref="B" /></ObjectType>
                <ObjectType name="B" id="0x2"><Base ref="A" /><Base ref="A" /></ObjectType>
                </Namespace></Package></MetaInfo>"#,
            )
            .unwrap();
        let layout = model.layout(1).unwrap();
        assert!(layout.is_a("B"));
    }

    #[test]
    fn what_is_not_a_type_model_is_refused() {
        let mut model = TypeModel::default();
        assert!(model.add_document("<Other />").is_err());
        assert!(model.add_document("<MetaInfo><Package").is_err());
        assert!(model
            .add_document("<!DOCTYPE x [<!ENTITY a 'b'>]><MetaInfo />")
            .is_err());
    }
}
