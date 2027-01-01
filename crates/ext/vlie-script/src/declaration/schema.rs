// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a script reads of a declaration, one type per form of the data model.

use vlie_extension_starlark::Stability;

use crate::api::{LIMIT, Method, PAGED, PLAIN, Type, field, record, sometimes};

/// The declaration of `Declaration`.
pub(crate) const DECLARATION: Type = Type {
    name: "Declaration",
    doc: "Any declaration; see its `kinds`.",
    example: "workspace.find(\"p.Shape\").items[0]",
    base: None,
    fields: &[
        field("kind", "str", "`class`, `method`, `parameter` and so on."),
        field("name", "str", "Its name."),
        field(
            "target",
            "str | None",
            "Text that selects it in a later run.",
        )
        .shown_by("workspace.find(\"p.Shape\").items[0].target"),
        field("location", "Location | None", "Where its name is."),
        field(
            "language",
            "str",
            "`java`, `kotlin`, `kotlin_script` or `unknown`.",
        ),
        field(
            "owner",
            "Declaration | None",
            "What it is declared in or is a part of.",
        )
        .shown_by("workspace.find(\"p.Shape#area\").items[0].owner"),
        field("type", "TypeRef | None", "Its declared or inferred type.")
            .shown_by("workspace.find(\"p.Shape#sides\").items[0].type"),
    ],
    methods: &[
        Method {
            name: "refs",
            params: &[LIMIT],
            returns: "Page[Reference]",
            doc: "Its references, the declaration itself left out.",
            errors: &["`limit` is below 1"],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.find(\"p.Shape#area\").items[0].refs()",
        },
        Method {
            name: "impls",
            params: &[LIMIT],
            returns: "Page[Declaration]",
            doc: "The types that extend it, or the members that override it.",
            errors: &["`limit` is below 1"],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.find(\"p.Shape#area\").items[0].impls()",
        },
        Method {
            name: "callers",
            params: &[LIMIT],
            returns: "Page[Call]",
            doc: "The declarations that call it, with the call sites.",
            errors: &["`limit` is below 1"],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.find(\"p.Shape#area\").items[0].callers()",
        },
        Method {
            name: "callees",
            params: &[LIMIT],
            returns: "Page[Call]",
            doc: "The declarations it calls, with the call sites.",
            errors: &["`limit` is below 1"],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.find(\"p.Shape#twice\").items[0].callees()",
        },
        Method {
            name: "supertypes",
            params: &[LIMIT],
            returns: "Page[Declaration]",
            doc: "A type's direct supertypes.",
            errors: &["the declaration isn't a type", "`limit` is below 1"],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.find(\"p.Square\").items[0].supertypes()",
        },
        Method {
            name: "subtypes",
            params: &[LIMIT],
            returns: "Page[Declaration]",
            doc: "A type's direct subtypes.",
            errors: &["the declaration isn't a type", "`limit` is below 1"],
            limits: PAGED,
            stability: Stability::Stable,
            example: "workspace.find(\"p.Shape\").items[0].subtypes()",
        },
        Method {
            name: "hover",
            params: &[],
            returns: "str | None",
            doc: "The hover text the editor shows, as Markdown.",
            errors: &[],
            limits: PLAIN,
            stability: Stability::Stable,
            example: "workspace.find(\"p.Shape#area\").items[0].hover()",
        },
    ],
};

/// The declaration of `ClassDecl`.
pub(crate) const CLASS: Type = Type {
    name: "ClassDecl",
    doc: "A class, interface, enum, record, annotation or object.",
    example: "workspace.find(\"p.Shape\").items[0]",
    base: Some(&DECLARATION),
    fields: &[
        field(
            "modality",
            "str",
            "`final`, `open`, `abstract` or `sealed`.",
        ),
        field("properties", "list[PropertyDecl]", "Its Kotlin properties.")
            .shown_by("workspace.find(\"q.Holder\").items[0].properties"),
        field(
            "access",
            "str",
            "`public`, `protected`, `package`, `internal` or `private`.",
        ),
        field("modifiers", "list[str]", "Its other written modifiers.")
            .shown_by("workspace.find(\"r.Rich\").items[0].modifiers"),
        field(
            "annotations",
            "list[AnnotationDecl]",
            "The annotations written on it.",
        )
        .shown_by("workspace.find(\"r.Rich\").items[0].annotations"),
        field("type_params", "list[TypeParamDecl]", "Its type parameters."),
        field("fields", "list[FieldDecl]", "Its fields."),
        field(
            "record_components",
            "list[ParamDecl]",
            "A record's components.",
        )
        .shown_by("workspace.find(\"r.Rich.Pair\").items[0].record_components"),
        field("constructors", "list[ConstructorDecl]", "Its constructors."),
        field("methods", "list[MethodDecl]", "Its methods."),
        field(
            "nested",
            "list[Declaration]",
            "The types and type aliases declared in it.",
        ),
        field(
            "enclosing",
            "list[str]",
            "The names of the types around it.",
        )
        .shown_by("workspace.find(\"r.Rich.Inner\").items[0].enclosing"),
        field("package", "str", "The file's package."),
        field("imports", "list[ImportDecl]", "The imports of its file."),
        field("superclass", "TypeRef | None", "The class it extends.")
            .shown_by("workspace.find(\"r.Rich\").items[0].superclass"),
        field("interfaces", "list[TypeRef]", "The interfaces it names.")
            .shown_by("workspace.find(\"r.Rich\").items[0].interfaces"),
    ],
    methods: &[],
};

/// The declaration of `MethodDecl`.
pub(crate) const METHOD: Type = Type {
    name: "MethodDecl",
    doc: "A method.",
    example: "workspace.find(\"p.Shape#area\").items[0]",
    base: Some(&DECLARATION),
    fields: &[
        field("params", "list[ParamDecl]", "Its parameters."),
        field("returns", "TypeRef | None", "The written return type."),
        field(
            "modality",
            "str",
            "`final`, `open`, `abstract` or `sealed`.",
        ),
        field(
            "receiver",
            "TypeRef | None",
            "A Kotlin extension's receiver.",
        )
        .shown_by("workspace.find(\"s.Member#ext\").items[0].receiver"),
        field(
            "access",
            "str",
            "`public`, `protected`, `package`, `internal` or `private`.",
        ),
        field("modifiers", "list[str]", "Its other written modifiers.")
            .shown_by("workspace.find(\"r.Rich#go\").items[0].modifiers"),
        field(
            "annotations",
            "list[AnnotationDecl]",
            "The annotations written on it.",
        ),
        field("type_params", "list[TypeParamDecl]", "Its type parameters.")
            .shown_by("workspace.find(\"r.Rich#go\").items[0].type_params"),
        field("throws", "list[TypeRef]", "The types its `throws` names.")
            .shown_by("workspace.find(\"r.Rich#go\").items[0].throws"),
    ],
    methods: &[],
};

/// The declaration of `ConstructorDecl`.
pub(crate) const CONSTRUCTOR: Type = Type {
    name: "ConstructorDecl",
    doc: "A constructor.",
    example: "workspace.find(\"p.Shape\").items[0].constructors[0]",
    base: Some(&DECLARATION),
    fields: &[
        field("params", "list[ParamDecl]", "Its parameters.")
            .shown_by("workspace.find(\"r.Rich\").items[0].constructors[0].params"),
        field(
            "access",
            "str",
            "`public`, `protected`, `package`, `internal` or `private`.",
        ),
        field(
            "annotations",
            "list[AnnotationDecl]",
            "The annotations written on it.",
        )
        .shown_by("workspace.find(\"r.Rich\").items[0].constructors[0].annotations"),
        field("type_params", "list[TypeParamDecl]", "Its type parameters.")
            .shown_by("workspace.find(\"r.Rich\").items[0].constructors[0].type_params"),
        field("throws", "list[TypeRef]", "The types its `throws` names.")
            .shown_by("workspace.find(\"r.Rich\").items[0].constructors[0].throws"),
    ],
    methods: &[],
};

/// The declaration of `FieldDecl`.
pub(crate) const FIELD: Type = Type {
    name: "FieldDecl",
    doc: "A field.",
    example: "workspace.find(\"p.Shape#sides\").items[0]",
    base: Some(&DECLARATION),
    fields: &[
        field(
            "access",
            "str",
            "`public`, `protected`, `package`, `internal` or `private`.",
        ),
        field("modifiers", "list[str]", "Its other written modifiers.")
            .shown_by("workspace.find(\"r.Rich#count\").items[0].modifiers"),
        field(
            "annotations",
            "list[AnnotationDecl]",
            "The annotations written on it.",
        )
        .shown_by("workspace.find(\"r.Rich#count\").items[0].annotations"),
        field("has_initializer", "bool", "Whether it has an initializer."),
    ],
    methods: &[],
};

/// The declaration of `TypeAliasDecl`.
pub(crate) const TYPE_ALIAS: Type = Type {
    name: "TypeAliasDecl",
    doc: "A Kotlin type alias.",
    example: "workspace.find(\"q.Side\").items[0]",
    base: Some(&DECLARATION),
    fields: &[
        field("package", "str", "The file's package."),
        field("access", "str", "Its declared access."),
        field("modifiers", "list[str]", "Its written modifiers.")
            .shown_by("workspace.find(\"q.Sides\").items[0].modifiers"),
        field(
            "annotations",
            "list[AnnotationDecl]",
            "The annotations written on it.",
        )
        .shown_by("workspace.find(\"q.Sides\").items[0].annotations"),
        field("type_params", "list[TypeParamDecl]", "Its type parameters.")
            .shown_by("workspace.find(\"q.Sides\").items[0].type_params"),
        field("aliased", "TypeRef", "The type it stands for, as written."),
    ],
    methods: &[],
};

/// The declaration of `PropertyDecl`.
pub(crate) const PROPERTY: Type = Type {
    name: "PropertyDecl",
    doc: "A Kotlin property.",
    example: "workspace.find(\"q.Holder#size\").items[0]",
    base: Some(&DECLARATION),
    fields: &[
        field(
            "receiver",
            "TypeRef | None",
            "A Kotlin extension's receiver.",
        )
        .shown_by("workspace.find(\"doubled\").items[0].receiver"),
        field(
            "access",
            "str",
            "`public`, `protected`, `package`, `internal` or `private`.",
        ),
        field(
            "modality",
            "str",
            "`final`, `open`, `abstract` or `sealed`.",
        ),
        field("modifiers", "list[str]", "Its other written modifiers.")
            .shown_by("workspace.find(\"MAX\").items[0].modifiers"),
        field(
            "annotations",
            "list[AnnotationDecl]",
            "The annotations written on it.",
        )
        .shown_by("workspace.find(\"doubled\").items[0].annotations"),
        field("mutable", "bool", "Whether it is a `var`."),
        field("has_initializer", "bool", "Whether it has an initializer."),
    ],
    methods: &[],
};

/// The declaration of `FunctionDecl`.
pub(crate) const FUNCTION: Type = Type {
    name: "FunctionDecl",
    doc: "A top-level Kotlin function.",
    example: "workspace.find(\"caller\").items[0]",
    base: Some(&DECLARATION),
    fields: &[
        field("package", "str", "The file's package."),
        field("params", "list[ParamDecl]", "Its parameters.")
            .shown_by("workspace.find(\"extend\").items[0].params"),
        field("returns", "TypeRef | None", "The written return type."),
        field(
            "receiver",
            "TypeRef | None",
            "A Kotlin extension's receiver.",
        )
        .shown_by("workspace.find(\"extend\").items[0].receiver"),
        field(
            "access",
            "str",
            "`public`, `protected`, `package`, `internal` or `private`.",
        ),
        field("modifiers", "list[str]", "Its other written modifiers.")
            .shown_by("workspace.find(\"extend\").items[0].modifiers"),
        field(
            "annotations",
            "list[AnnotationDecl]",
            "The annotations written on it.",
        )
        .shown_by("workspace.find(\"extend\").items[0].annotations"),
        field("type_params", "list[TypeParamDecl]", "Its type parameters.")
            .shown_by("workspace.find(\"extend\").items[0].type_params"),
    ],
    methods: &[],
};

/// The declaration of `EnumConstantDecl`.
pub(crate) const ENUM_CONSTANT: Type = Type {
    name: "EnumConstantDecl",
    doc: "An enum constant.",
    example: "workspace.find(\"p.Shape.Color#RED\").items[0]",
    base: Some(&DECLARATION),
    fields: &[field(
        "annotations",
        "list[AnnotationDecl]",
        "The annotations written on it.",
    )
    .shown_by("workspace.find(\"r.Rich.Kind#ONE\").items[0].annotations")],
    methods: &[],
};

/// The declaration of `ParamDecl`.
pub(crate) const PARAMETER: Type = Type {
    name: "ParamDecl",
    doc: "A parameter or record component.",
    example: "workspace.find(\"p.Shape#area\").items[0].params[0]",
    base: Some(&DECLARATION),
    fields: &[field(
        "annotations",
        "list[AnnotationDecl]",
        "The annotations written on it.",
    )
    .shown_by("workspace.find(\"r.Rich\").items[0].constructors[0].params[0].annotations")],
    methods: &[],
};

/// The declaration of `TypeParamDecl`.
pub(crate) const TYPE_PARAMETER: Type = Type {
    name: "TypeParamDecl",
    doc: "A type parameter.",
    example: "workspace.find(\"p.Shape\").items[0].type_params[0]",
    base: Some(&DECLARATION),
    fields: &[field("bounds", "list[TypeRef]", "Its bounds.")
        .shown_by("workspace.find(\"r.Rich\").items[0].type_params[0].bounds")],
    methods: &[],
};

/// The declaration of `AnnotationDecl`.
pub(crate) const ANNOTATION: Type = Type {
    name: "AnnotationDecl",
    doc: "An annotation written on a declaration.",
    example: "workspace.find(\"p.Shape#area\").items[0].annotations[0]",
    base: Some(&DECLARATION),
    fields: &[
        field(
            "qualified_name",
            "str | None",
            "The name its file's imports give it.",
        )
        .shown_by("workspace.find(\"r.Rich\").items[0].annotations[0].qualified_name"),
        field("values", "dict", "Each element's value by its name."),
    ],
    methods: &[],
};

/// The declaration of `ImportDecl`.
pub(crate) const IMPORT: Type = Type {
    name: "ImportDecl",
    doc: "An import of a class's file.",
    example: "workspace.find(\"p.Shape\").items[0].imports[0]",
    base: Some(&DECLARATION),
    fields: &[
        field("path", "str", "The dotted path, without `.*`."),
        field("static", "bool", "Whether it is `import static`."),
        field("star", "bool", "Whether it ends in `.*`."),
    ],
    methods: &[],
};

/// The declaration of `LocalDecl`.
pub(crate) const LOCAL: Type = Type {
    name: "LocalDecl",
    doc: "A local variable or other declaration inside a body.",
    example: "workspace.file(\"src/p/Shape.java\").resolve((9, 52))[0]",
    base: Some(&DECLARATION),
    fields: &[],
    methods: &[],
};

/// The declaration of `TypeRef`.
pub(crate) const TYPE_REF: Type = record(
    "TypeRef",
    "A type as written; `kind` says which other fields it has.",
    "workspace.find(\"p.Shape#area\").items[0].type",
    &[
        field(
            "kind",
            "str",
            "`class`, `primitive`, `array`, `wildcard`, `intersection`, `function` or `other`.",
        ),
        sometimes(
            "name",
            "str",
            "A `class` or `primitive`: the name as written.",
        ),
        sometimes("args", "list[TypeRef]", "A `class`: its type arguments.")
            .shown_by("workspace.find(\"p.Bag#some\").items[0].type.args"),
        sometimes("nullable", "str", "`unknown`, `nullable` or `not_null`.")
            .shown_by("workspace.find(\"p.Bag#some\").items[0].type.nullable"),
        sometimes("element", "TypeRef", "An `array`: what it holds.")
            .shown_by("workspace.find(\"p.Bag#many\").items[0].type.element"),
        sometimes(
            "bound",
            "str | None",
            "A `wildcard`: `extends`, `super` or `None`.",
        )
        .shown_by("workspace.find(\"p.Bag#some\").items[0].type.args[0].bound"),
        sometimes("type", "TypeRef | None", "A `wildcard`: the bound's type.")
            .shown_by("workspace.find(\"p.Bag#some\").items[0].type.args[0].type"),
        sometimes("types", "list[TypeRef]", "An `intersection`: its types.")
            .shown_by("workspace.find(\"p.Bag\").items[0].type_params[0].bounds[0].types"),
        sometimes("receiver", "TypeRef | None", "A `function`: its receiver.")
            .shown_by("workspace.find(\"q.block\").items[0].type.receiver"),
        sometimes(
            "params",
            "list[TypeRef]",
            "A `function`: its parameter types.",
        )
        .shown_by("workspace.find(\"q.block\").items[0].type.params"),
        sometimes("ret", "TypeRef", "A `function`: its return type.")
            .shown_by("workspace.find(\"q.block\").items[0].type.ret"),
        sometimes("suspend", "bool", "A `function`: whether it suspends.")
            .shown_by("workspace.find(\"q.block\").items[0].type.suspend"),
        sometimes(
            "function_kind",
            "str",
            "A `function`: `function` or `reflective`.",
        )
        .shown_by("workspace.find(\"q.block\").items[0].type.function_kind"),
    ],
);

/// The declaration of `Call`.
pub(crate) const CALL: Type = record(
    "Call",
    "One other end of a declaration's calls.",
    "workspace.find(\"p.Shape#area\").items[0].callers().items[0]",
    &[
        field("declaration", "Declaration", "The caller, or the callee."),
        field("sites", "list[Location]", "Where the calls are."),
        field("total", "int", "How many calls there are."),
        field("truncated", "bool", "Whether `limit` cut the sites."),
    ],
);

/// The declaration of `Reference`.
pub(crate) const REFERENCE: Type = record(
    "Reference",
    "One reference to a declaration.",
    "workspace.find(\"p.Shape#area\").items[0].refs().items[0]",
    &[
        field("location", "Location", "Where it is."),
        field(
            "kind",
            "str",
            "`read`, `write`, `import`, `type`, `operator` or `declaration`.",
        ),
    ],
);
