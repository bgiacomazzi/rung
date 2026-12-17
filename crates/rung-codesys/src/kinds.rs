//! The identifiers the files give object types, and what each is.
//!
//! A type is a GUID in the file; the file does not say what the GUID is
//! called.

/// What an object in the project tree is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Pou,
    Method,
    InterfaceMethod,
    Property,
    Accessor,
    InterfaceAccessor,
    Action,
    Transition,
    DataType,
    Interface,
    GlobalList,
    PersistentList,
    NetworkList,
    Folder,
    LibraryManager,
    Device,
    PlcLogic,
    Application,
    TaskConfiguration,
    Task,
    ProjectSettings,
    ProjectInformation,
    /// Named, not read: what the vendor tree shows it as.
    Other(&'static str),
    Unknown,
}

pub(crate) fn kind(type_id: &str) -> Kind {
    match type_id {
        "6f9dac99-8de1-4efc-8465-68ac443b7d08" => Kind::Pou,
        // The POUs for implicit checks (CheckBounds and the like).
        "c3fc9989-e24b-4002-a2c7-827a0a2595f4" => Kind::Pou,
        "f8a58466-d7f6-439f-bbb8-d4600e41d099" => Kind::Method,
        "f89f7675-27f1-46b3-8abb-b7da8e774ffd" => Kind::InterfaceMethod,
        "5a3b8626-d3e9-4f37-98b5-66420063d91e" => Kind::Property,
        "792f2eb6-721e-4e64-ba20-bc98351056db" => Kind::Accessor,
        "28747452-a93d-4b34-8d05-d2c6018edd7d" => Kind::InterfaceAccessor,
        "8ac092e5-3128-4e26-9e7e-11016c6684f2" => Kind::Action,
        "a10c6218-cb94-436f-91c6-e1652575253d" => Kind::Transition,
        "2db5746d-d284-4425-9f7f-2663a34b0ebc" => Kind::DataType,
        // An enumeration that carries a text list.
        "40989022-e4d2-4dc7-89d2-9a412930b20e" => Kind::DataType,
        "6654496c-404d-479a-aad2-8551054e5f1e" => Kind::Interface,
        "ffbfa93a-b94d-45fc-a329-229860183b1d" => Kind::GlobalList,
        "261bd6e6-249c-4232-bb6f-84c2fbeef430" => Kind::PersistentList,
        "722bc402-e00b-490a-8138-0a7d01b3426e" => Kind::NetworkList,
        "738bea1e-99bb-4f04-90bb-a7a567e74e3a" => Kind::Folder,
        "adb5cb65-8e1d-4a00-b70a-375ea27582f3" => Kind::LibraryManager,
        "225bfe47-7336-4dbc-9419-4105a7c831fa" => Kind::Device,
        "40b404f9-e5dc-42c6-907f-c89f4a517386" => Kind::PlcLogic,
        "639b491f-5557-464c-af91-1471bac9f549" => Kind::Application,
        "ae1de277-a207-4a28-9efb-456c06bd52f3" => Kind::TaskConfiguration,
        "98a2708a-9b18-4f31-82ed-a1465b24fa2d" => Kind::Task,
        "8753fe6f-4a22-4320-8103-e553c4fc8e04" => Kind::ProjectSettings,
        "085afe48-c5d8-4ea5-ab0d-b35701fa6009" => Kind::ProjectInformation,
        "f18bec89-9fef-401d-9953-2f11739a6808" => Kind::Other("visualisation"),
        "4d3fdb8f-ab50-4c35-9d3a-d4bb9bb9a628" => Kind::Other("visualisation manager"),
        "0fdbf158-1ae0-47d9-9269-cd84be308e9d" | "bc63f5fa-d286-4786-994e-7b27e4f97bd5" => {
            Kind::Other("visualisation target")
        }
        "2bef0454-1bd3-412a-ac2c-af0f31dbc40f" | "63784cbb-9ba0-45e6-9d69-babf3f040511" => {
            Kind::Other("text list")
        }
        "bb0b9044-714e-4614-ad3e-33cbdf34d16b" | "795b536d-9cec-4fc3-a972-50e1e08d20e8" => {
            Kind::Other("image pool")
        }
        "9001d745-b9c5-4d77-90b7-b29c3f77a23b" | "a56744ff-693f-4597-95f9-0e1c529fffc2" => {
            Kind::Other("attached file")
        }
        "085766fd-043e-4545-8e8d-d651d56d5d3b" => Kind::Other("device slot"),
        "e9159722-55bc-49e5-8034-fbd278ef718f" => Kind::Other("device connector"),
        "f7aa3620-8073-4c91-b6ec-86ed9eb60303" => Kind::Other("trace"),
        "21d4fe94-4123-4e23-9091-ead220afbd1f" => Kind::Other("symbol configuration"),
        "55fce3f2-a3ee-4e8d-9ae0-7ce1efc6092b" => Kind::Other("class diagram"),
        "09ecc42e-586d-4a08-932f-5bdcac20bb55" | "6b3dfb6a-1865-4356-a39b-1fe0ef89651c" => {
            Kind::Other("recipe")
        }
        "c0a56ce5-14a3-4757-ac56-3eab44c974b3"
        | "21f4ed1d-ec95-4666-820e-4abf64d93d6b"
        | "b8b46f61-c7c1-4259-87e4-26fe674798f9"
        | "5bd56248-46fc-4108-be33-ed01ad87d070" => Kind::Other("alarm configuration"),
        _ => Kind::Unknown,
    }
}

/// What the editor of an implementation is called, for the ones that are
/// named and not drawn. `None` for an identifier not seen before.
pub(crate) fn editor(type_id: &str) -> Option<(&'static str, rung_model::Language)> {
    use rung_model::Language;
    Some(match type_id {
        "32d3375e-c010-41e2-9e43-b2fbf4f2b374" | "30124a67-851d-45eb-873a-0374fa1cfa68" => {
            ("CFC", Language::Other("CFC".to_string()))
        }
        "74f81948-1328-492c-b6c1-a9ea72048b28" => ("SFC", Language::SequentialChart),
        "9b0dd937-6691-44b8-b0c0-27601a5e098a" => {
            ("StateChart", Language::Other("StateChart".to_string()))
        }
        _ => return None,
    })
}
