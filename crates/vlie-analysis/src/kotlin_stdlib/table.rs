// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The table's entries.

use super::{CalleeKind, Facts, StdlibFn};

const fn func(
    id: &'static str,
    name: &'static str,
    receiver: Option<&'static str>,
    params: &'static [&'static str],
    facts: Facts,
) -> StdlibFn {
    StdlibFn {
        id,
        kind: CalleeKind::Function,
        name,
        receiver,
        params,
        facts,
    }
}

const fn prop(id: &'static str, name: &'static str, receiver: Option<&'static str>) -> StdlibFn {
    StdlibFn {
        id,
        kind: CalleeKind::Property,
        name,
        receiver,
        params: &[],
        facts: Facts::PURE,
    }
}

const ITERABLE: Option<&str> = Some("kotlin.collections.Iterable");
const LIST: Option<&str> = Some("kotlin.collections.List");
const COLLECTION: Option<&str> = Some("kotlin.collections.Collection");
const MAP: Option<&str> = Some("kotlin.collections.Map");
const CHARS: Option<&str> = Some("kotlin.CharSequence");
const STRING: Option<&str> = Some("kotlin.String");
const ANY: Option<&str> = Some("kotlin.Any");
const FN0: &str = "kotlin.Function0";
const FN2: &str = "kotlin.Function2";
const FN1: &str = "kotlin.Function1";
const INT: &str = "kotlin.Int";
const BOOL: &str = "kotlin.Boolean";
const STR: &str = "kotlin.String";
const CHAR: &str = "kotlin.Char";
const RESULT: Option<&str> = Some("kotlin.Result");
const INT_RECEIVER: Option<&str> = Some("kotlin.Int");
const OBJ: &str = "kotlin.Any";

/// The table. Overloads are keyed by receiver and parameter classes, so two
/// entries never share the same name, receiver and parameters.
#[rustfmt::skip]
pub(super) static TABLE: &[StdlibFn] = &[
    // kotlin.collections: element access.
    func("Iterable.first", "kotlin.collections.first", ITERABLE, &[], Facts::PURE),
    func("Iterable.first(Function1)", "kotlin.collections.first", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.firstOrNull", "kotlin.collections.firstOrNull", ITERABLE, &[], Facts::PURE),
    func("Iterable.firstOrNull(Function1)", "kotlin.collections.firstOrNull", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.last", "kotlin.collections.last", ITERABLE, &[], Facts::PURE),
    func("Iterable.last(Function1)", "kotlin.collections.last", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.lastOrNull", "kotlin.collections.lastOrNull", ITERABLE, &[], Facts::PURE),
    func("Iterable.lastOrNull(Function1)", "kotlin.collections.lastOrNull", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("List.first", "kotlin.collections.first", LIST, &[], Facts::PURE),
    func("List.firstOrNull", "kotlin.collections.firstOrNull", LIST, &[], Facts::PURE),
    func("List.last", "kotlin.collections.last", LIST, &[], Facts::PURE),
    func("List.lastOrNull", "kotlin.collections.lastOrNull", LIST, &[], Facts::PURE),
    func("List.getOrNull", "kotlin.collections.getOrNull", LIST, &[INT], Facts::PURE),
    // kotlin.collections: transformation.
    func("Iterable.filter", "kotlin.collections.filter", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.filterNot", "kotlin.collections.filterNot", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.filterNotNull", "kotlin.collections.filterNotNull", ITERABLE, &[], Facts::PURE),
    func("Iterable.map", "kotlin.collections.map", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.mapNotNull", "kotlin.collections.mapNotNull", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.flatMap", "kotlin.collections.flatMap", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.associateWith", "kotlin.collections.associateWith", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.associateBy", "kotlin.collections.associateBy", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.sorted", "kotlin.collections.sorted", ITERABLE, &[], Facts::PURE),
    func("Iterable.sortedBy", "kotlin.collections.sortedBy", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.toList", "kotlin.collections.toList", ITERABLE, &[], Facts::PURE),
    func("Iterable.toSet", "kotlin.collections.toSet", ITERABLE, &[], Facts::PURE),
    func("Iterable.toMutableList", "kotlin.collections.toMutableList", ITERABLE, &[], Facts::PURE),
    func("Iterable.asSequence", "kotlin.collections.asSequence", ITERABLE, &[], Facts::PURE),
    func("Iterable.minOrNull", "kotlin.collections.minOrNull", ITERABLE, &[], Facts::PURE),
    func("Iterable.maxOrNull", "kotlin.collections.maxOrNull", ITERABLE, &[], Facts::PURE),
    func("Iterable.minByOrNull", "kotlin.collections.minByOrNull", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.maxByOrNull", "kotlin.collections.maxByOrNull", ITERABLE, &[FN1], Facts::PURE_INLINE),
    // kotlin.collections: predicates and counting.
    func("Iterable.any", "kotlin.collections.any", ITERABLE, &[], Facts::PURE),
    func("Iterable.any(Function1)", "kotlin.collections.any", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.all", "kotlin.collections.all", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.none", "kotlin.collections.none", ITERABLE, &[], Facts::PURE),
    func("Iterable.none(Function1)", "kotlin.collections.none", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.count", "kotlin.collections.count", ITERABLE, &[], Facts::PURE),
    func("Iterable.count(Function1)", "kotlin.collections.count", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.forEach", "kotlin.collections.forEach", ITERABLE, &[FN1], Facts::SCOPE),
    prop("Collection.size", "kotlin.collections.Collection.size", None),
    prop("List.size", "kotlin.collections.List.size", None),
    prop("Set.size", "kotlin.collections.Set.size", None),
    prop("Map.size", "kotlin.collections.Map.size", None),
    func("List.isEmpty", "kotlin.collections.List.isEmpty", None, &[], Facts::PURE),
    func("Set.isEmpty", "kotlin.collections.Set.isEmpty", None, &[], Facts::PURE),
    func("Map.isEmpty", "kotlin.collections.Map.isEmpty", None, &[], Facts::PURE),
    func("Collection.count", "kotlin.collections.count", COLLECTION, &[], Facts::PURE),
    func("List.last(Function1)", "kotlin.collections.last", LIST, &[FN1], Facts::PURE_INLINE),
    func("List.lastOrNull(Function1)", "kotlin.collections.lastOrNull", LIST, &[FN1], Facts::PURE_INLINE),
    func("List.dropLast", "kotlin.collections.dropLast", LIST, &[INT], Facts::PURE),
    func("Iterable.filterIsInstance", "kotlin.collections.filterIsInstance", ITERABLE, &[], Facts::PURE),
    func("Iterable.associate", "kotlin.collections.associate", ITERABLE, &[FN1], Facts::PURE_INLINE),
    func("Iterable.mapIndexed", "kotlin.collections.mapIndexed", ITERABLE, &[FN2], Facts::PURE_INLINE),
    func("Iterable.withIndex", "kotlin.collections.withIndex", ITERABLE, &[], Facts::PURE),
    func("Map.forEach(Function1)", "kotlin.collections.forEach", MAP, &[FN1], Facts::SCOPE),
    prop("Collection.indices", "kotlin.collections.indices", COLLECTION),
    func("Int.until", "kotlin.ranges.until", INT_RECEIVER, &[INT], Facts::PURE),
    func("Collection.isEmpty", "kotlin.collections.Collection.isEmpty", None, &[], Facts::PURE),
    func("Collection.isNotEmpty", "kotlin.collections.isNotEmpty", COLLECTION, &[], Facts::PURE),
    func("Collection.isNullOrEmpty", "kotlin.collections.isNullOrEmpty", COLLECTION, &[], Facts::PURE),
    func("Collection.ifEmpty", "kotlin.collections.ifEmpty", COLLECTION, &[FN0], Facts::SCOPE),
    prop("List.lastIndex", "kotlin.collections.lastIndex", LIST),
    // kotlin.collections: builders and maps.
    func("List(Int, Function1)", "kotlin.collections.List", None, &[INT, FN1], Facts::PURE_INLINE),
    func("MutableList(Int, Function1)", "kotlin.collections.MutableList", None, &[INT, FN1], Facts::PURE_INLINE),
    func("emptyList", "kotlin.collections.emptyList", None, &[], Facts::PURE),
    func("listOf(Any)", "kotlin.collections.listOf", None, &[OBJ], Facts::PURE),
    func("buildList(Function1)", "kotlin.collections.buildList", None, &[FN1], Facts::SCOPE),
    func("Map.getOrDefault", "kotlin.collections.Map.getOrDefault", None, &[OBJ, OBJ], Facts::PURE),
    func("Map.getOrElse", "kotlin.collections.getOrElse", MAP, &[OBJ, FN0], Facts::PURE_INLINE),
    func("Map.getValue", "kotlin.collections.getValue", MAP, &[OBJ], Facts::PURE),
    // kotlin.text.
    prop("CharSequence.length", "kotlin.CharSequence.length", None),
    prop("String.length", "kotlin.String.length", None),
    prop("CharSequence.indices", "kotlin.text.indices", CHARS),
    func("CharSequence.take", "kotlin.text.take", CHARS, &[INT], Facts::PURE),
    func("CharSequence.dropLast", "kotlin.text.dropLast", CHARS, &[INT], Facts::PURE),
    func("String.dropLast", "kotlin.text.dropLast", STRING, &[INT], Facts::PURE),
    func("String.substringAfter(String, String)", "kotlin.text.substringAfter", STRING, &[STR, STR], Facts::PURE),
    func("String.substringAfter(Char, String)", "kotlin.text.substringAfter", STRING, &[CHAR, STR], Facts::PURE),
    func("String.substringBefore(String, String)", "kotlin.text.substringBefore", STRING, &[STR, STR], Facts::PURE),
    func("String.substringBefore(Char, String)", "kotlin.text.substringBefore", STRING, &[CHAR, STR], Facts::PURE),
    func("CharSequence.isEmpty", "kotlin.text.isEmpty", CHARS, &[], Facts::PURE),
    func("CharSequence.isNotEmpty", "kotlin.text.isNotEmpty", CHARS, &[], Facts::PURE),
    func("CharSequence.isBlank", "kotlin.text.isBlank", CHARS, &[], Facts::PURE),
    func("CharSequence.isNotBlank", "kotlin.text.isNotBlank", CHARS, &[], Facts::PURE),
    func("CharSequence.isNullOrEmpty", "kotlin.text.isNullOrEmpty", CHARS, &[], Facts::PURE),
    func("CharSequence.isNullOrBlank", "kotlin.text.isNullOrBlank", CHARS, &[], Facts::PURE),
    func("CharSequence.ifEmpty", "kotlin.text.ifEmpty", CHARS, &[FN0], Facts::SCOPE),
    func("CharSequence.ifBlank", "kotlin.text.ifBlank", CHARS, &[FN0], Facts::SCOPE),
    func("CharSequence.substring(Int, Int)", "kotlin.text.substring", CHARS, &[INT, INT], Facts::PURE),
    func("String.substring(Int)", "kotlin.text.substring", STRING, &[INT], Facts::PURE),
    func("String.substring(Int, Int)", "kotlin.text.substring", STRING, &[INT, INT], Facts::PURE),
    func("String.take", "kotlin.text.take", STRING, &[INT], Facts::PURE),
    func("String.toIntOrNull", "kotlin.text.toIntOrNull", STRING, &[], Facts::PURE),
    func("buildString(Function1)", "kotlin.text.buildString", None, &[FN1], Facts::SCOPE),
    // kotlin: scope functions.
    func("let", "kotlin.let", ANY, &[FN1], Facts::SCOPE),
    func("also", "kotlin.also", ANY, &[FN1], Facts::RETURNS_RECEIVER),
    func("apply", "kotlin.apply", ANY, &[FN1], Facts::RETURNS_RECEIVER),
    func("run", "kotlin.run", ANY, &[FN1], Facts::SCOPE),
    func("run(Function0)", "kotlin.run", None, &[FN0], Facts::SCOPE),
    func("with", "kotlin.with", None, &[OBJ, FN1], Facts::SCOPE),
    func("takeIf", "kotlin.takeIf", ANY, &[FN1], Facts::PURE_INLINE),
    func("takeUnless", "kotlin.takeUnless", ANY, &[FN1], Facts::PURE_INLINE),
    func("repeat", "kotlin.repeat", None, &[INT, FN1], Facts::SCOPE),
    // kotlin: preconditions.
    func("require(Boolean)", "kotlin.require", None, &[BOOL], Facts::NONE),
    func("require(Boolean, Function0)", "kotlin.require", None, &[BOOL, FN0], Facts::SCOPE),
    func("check(Boolean)", "kotlin.check", None, &[BOOL], Facts::NONE),
    func("check(Boolean, Function0)", "kotlin.check", None, &[BOOL, FN0], Facts::SCOPE),
    func("requireNotNull(Any)", "kotlin.requireNotNull", None, &[OBJ], Facts::NONE),
    func("requireNotNull(Any, Function0)", "kotlin.requireNotNull", None, &[OBJ, FN0], Facts::SCOPE),
    func("checkNotNull(Any)", "kotlin.checkNotNull", None, &[OBJ], Facts::NONE),
    func("checkNotNull(Any, Function0)", "kotlin.checkNotNull", None, &[OBJ, FN0], Facts::SCOPE),
    // kotlin: results.
    func("runCatching", "kotlin.runCatching", ANY, &[FN1], Facts::SCOPE),
    func("runCatching(Function0)", "kotlin.runCatching", None, &[FN0], Facts::SCOPE),
    func("Result.getOrThrow", "kotlin.getOrThrow", RESULT, &[], Facts::NONE),
    // kotlin: pairs.
    StdlibFn {
        id: "Pair",
        kind: CalleeKind::Constructor,
        name: "kotlin.Pair",
        receiver: None,
        params: &[OBJ, OBJ],
        facts: Facts::PURE,
    },
    func("to", "kotlin.to", ANY, &[OBJ], Facts::PURE),
];
