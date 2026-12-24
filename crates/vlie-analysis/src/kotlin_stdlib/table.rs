// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The table's entries.

use vlie_common::KotlinVersion;

use super::{CalleeKind, Facts, StdlibFn};

const V1_0: KotlinVersion = KotlinVersion::MIN;
const V1_1: KotlinVersion = KotlinVersion::new(1, 1);
const V1_3: KotlinVersion = KotlinVersion::V1_3;
const V1_4: KotlinVersion = KotlinVersion::V1_4;
const V1_6: KotlinVersion = KotlinVersion::new(1, 6);

const fn func(
    id: &'static str,
    name: &'static str,
    receiver: Option<&'static str>,
    params: &'static [&'static str],
    since: KotlinVersion,
    facts: Facts,
) -> StdlibFn {
    StdlibFn {
        id,
        kind: CalleeKind::Function,
        name,
        receiver,
        params,
        since,
        facts,
    }
}

const fn prop(
    id: &'static str,
    name: &'static str,
    receiver: Option<&'static str>,
    since: KotlinVersion,
) -> StdlibFn {
    StdlibFn {
        id,
        kind: CalleeKind::Property,
        name,
        receiver,
        params: &[],
        since,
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
    func("Iterable.first", "kotlin.collections.first", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.first(Function1)", "kotlin.collections.first", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.firstOrNull", "kotlin.collections.firstOrNull", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.firstOrNull(Function1)", "kotlin.collections.firstOrNull", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.last", "kotlin.collections.last", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.last(Function1)", "kotlin.collections.last", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.lastOrNull", "kotlin.collections.lastOrNull", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.lastOrNull(Function1)", "kotlin.collections.lastOrNull", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("List.first", "kotlin.collections.first", LIST, &[], V1_0, Facts::PURE),
    func("List.firstOrNull", "kotlin.collections.firstOrNull", LIST, &[], V1_0, Facts::PURE),
    func("List.last", "kotlin.collections.last", LIST, &[], V1_0, Facts::PURE),
    func("List.lastOrNull", "kotlin.collections.lastOrNull", LIST, &[], V1_0, Facts::PURE),
    func("List.getOrNull", "kotlin.collections.getOrNull", LIST, &[INT], V1_0, Facts::PURE),
    // kotlin.collections: transformation.
    func("Iterable.filter", "kotlin.collections.filter", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.filterNot", "kotlin.collections.filterNot", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.filterNotNull", "kotlin.collections.filterNotNull", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.map", "kotlin.collections.map", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.mapNotNull", "kotlin.collections.mapNotNull", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.flatMap", "kotlin.collections.flatMap", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.associateWith", "kotlin.collections.associateWith", ITERABLE, &[FN1], V1_3, Facts::PURE_INLINE),
    func("Iterable.associateBy", "kotlin.collections.associateBy", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.sorted", "kotlin.collections.sorted", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.sortedBy", "kotlin.collections.sortedBy", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.toList", "kotlin.collections.toList", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.toSet", "kotlin.collections.toSet", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.toMutableList", "kotlin.collections.toMutableList", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.asSequence", "kotlin.collections.asSequence", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.minOrNull", "kotlin.collections.minOrNull", ITERABLE, &[], V1_4, Facts::PURE),
    func("Iterable.maxOrNull", "kotlin.collections.maxOrNull", ITERABLE, &[], V1_4, Facts::PURE),
    func("Iterable.minByOrNull", "kotlin.collections.minByOrNull", ITERABLE, &[FN1], V1_4, Facts::PURE_INLINE),
    func("Iterable.maxByOrNull", "kotlin.collections.maxByOrNull", ITERABLE, &[FN1], V1_4, Facts::PURE_INLINE),
    // kotlin.collections: predicates and counting.
    func("Iterable.any", "kotlin.collections.any", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.any(Function1)", "kotlin.collections.any", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.all", "kotlin.collections.all", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.none", "kotlin.collections.none", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.none(Function1)", "kotlin.collections.none", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.count", "kotlin.collections.count", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.count(Function1)", "kotlin.collections.count", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.forEach", "kotlin.collections.forEach", ITERABLE, &[FN1], V1_0, Facts::SCOPE),
    prop("Collection.size", "kotlin.collections.Collection.size", None, V1_0),
    prop("List.size", "kotlin.collections.List.size", None, V1_0),
    prop("Set.size", "kotlin.collections.Set.size", None, V1_0),
    prop("Map.size", "kotlin.collections.Map.size", None, V1_0),
    func("List.isEmpty", "kotlin.collections.List.isEmpty", None, &[], V1_0, Facts::PURE),
    func("Set.isEmpty", "kotlin.collections.Set.isEmpty", None, &[], V1_0, Facts::PURE),
    func("Map.isEmpty", "kotlin.collections.Map.isEmpty", None, &[], V1_0, Facts::PURE),
    func("Collection.count", "kotlin.collections.count", COLLECTION, &[], V1_0, Facts::PURE),
    func("List.last(Function1)", "kotlin.collections.last", LIST, &[FN1], V1_0, Facts::PURE_INLINE),
    func("List.lastOrNull(Function1)", "kotlin.collections.lastOrNull", LIST, &[FN1], V1_0, Facts::PURE_INLINE),
    func("List.dropLast", "kotlin.collections.dropLast", LIST, &[INT], V1_0, Facts::PURE),
    func("Iterable.filterIsInstance", "kotlin.collections.filterIsInstance", ITERABLE, &[], V1_0, Facts::PURE),
    func("Iterable.associate", "kotlin.collections.associate", ITERABLE, &[FN1], V1_0, Facts::PURE_INLINE),
    func("Iterable.mapIndexed", "kotlin.collections.mapIndexed", ITERABLE, &[FN2], V1_0, Facts::PURE_INLINE),
    func("Iterable.withIndex", "kotlin.collections.withIndex", ITERABLE, &[], V1_0, Facts::PURE),
    func("Map.forEach(Function1)", "kotlin.collections.forEach", MAP, &[FN1], V1_0, Facts::SCOPE),
    prop("Collection.indices", "kotlin.collections.indices", COLLECTION, V1_0),
    func("Int.until", "kotlin.ranges.until", INT_RECEIVER, &[INT], V1_0, Facts::PURE),
    func("Collection.isEmpty", "kotlin.collections.Collection.isEmpty", None, &[], V1_0, Facts::PURE),
    func("Collection.isNotEmpty", "kotlin.collections.isNotEmpty", COLLECTION, &[], V1_0, Facts::PURE),
    func("Collection.isNullOrEmpty", "kotlin.collections.isNullOrEmpty", COLLECTION, &[], V1_3, Facts::PURE),
    func("Collection.ifEmpty", "kotlin.collections.ifEmpty", COLLECTION, &[FN0], V1_3, Facts::SCOPE),
    prop("List.lastIndex", "kotlin.collections.lastIndex", LIST, V1_0),
    // kotlin.collections: builders and maps.
    func("List(Int, Function1)", "kotlin.collections.List", None, &[INT, FN1], V1_1, Facts::PURE_INLINE),
    func("MutableList(Int, Function1)", "kotlin.collections.MutableList", None, &[INT, FN1], V1_1, Facts::PURE_INLINE),
    func("emptyList", "kotlin.collections.emptyList", None, &[], V1_0, Facts::PURE),
    func("listOf(Any)", "kotlin.collections.listOf", None, &[OBJ], V1_0, Facts::PURE),
    func("buildList(Function1)", "kotlin.collections.buildList", None, &[FN1], V1_6, Facts::SCOPE),
    func("Map.getOrDefault", "kotlin.collections.Map.getOrDefault", None, &[OBJ, OBJ], V1_1, Facts::PURE),
    func("Map.getOrElse", "kotlin.collections.getOrElse", MAP, &[OBJ, FN0], V1_0, Facts::PURE_INLINE),
    func("Map.getValue", "kotlin.collections.getValue", MAP, &[OBJ], V1_1, Facts::PURE),
    // kotlin.text.
    prop("CharSequence.length", "kotlin.CharSequence.length", None, V1_0),
    prop("String.length", "kotlin.String.length", None, V1_0),
    prop("CharSequence.indices", "kotlin.text.indices", CHARS, V1_0),
    func("CharSequence.take", "kotlin.text.take", CHARS, &[INT], V1_0, Facts::PURE),
    func("CharSequence.dropLast", "kotlin.text.dropLast", CHARS, &[INT], V1_0, Facts::PURE),
    func("String.dropLast", "kotlin.text.dropLast", STRING, &[INT], V1_0, Facts::PURE),
    func("String.substringAfter(String, String)", "kotlin.text.substringAfter", STRING, &[STR, STR], V1_0, Facts::PURE),
    func("String.substringAfter(Char, String)", "kotlin.text.substringAfter", STRING, &[CHAR, STR], V1_0, Facts::PURE),
    func("String.substringBefore(String, String)", "kotlin.text.substringBefore", STRING, &[STR, STR], V1_0, Facts::PURE),
    func("String.substringBefore(Char, String)", "kotlin.text.substringBefore", STRING, &[CHAR, STR], V1_0, Facts::PURE),
    func("CharSequence.isEmpty", "kotlin.text.isEmpty", CHARS, &[], V1_0, Facts::PURE),
    func("CharSequence.isNotEmpty", "kotlin.text.isNotEmpty", CHARS, &[], V1_0, Facts::PURE),
    func("CharSequence.isBlank", "kotlin.text.isBlank", CHARS, &[], V1_0, Facts::PURE),
    func("CharSequence.isNotBlank", "kotlin.text.isNotBlank", CHARS, &[], V1_0, Facts::PURE),
    func("CharSequence.isNullOrEmpty", "kotlin.text.isNullOrEmpty", CHARS, &[], V1_0, Facts::PURE),
    func("CharSequence.isNullOrBlank", "kotlin.text.isNullOrBlank", CHARS, &[], V1_0, Facts::PURE),
    func("CharSequence.ifEmpty", "kotlin.text.ifEmpty", CHARS, &[FN0], V1_3, Facts::SCOPE),
    func("CharSequence.ifBlank", "kotlin.text.ifBlank", CHARS, &[FN0], V1_3, Facts::SCOPE),
    func("CharSequence.substring(Int, Int)", "kotlin.text.substring", CHARS, &[INT, INT], V1_0, Facts::PURE),
    func("String.substring(Int)", "kotlin.text.substring", STRING, &[INT], V1_0, Facts::PURE),
    func("String.substring(Int, Int)", "kotlin.text.substring", STRING, &[INT, INT], V1_0, Facts::PURE),
    func("String.take", "kotlin.text.take", STRING, &[INT], V1_0, Facts::PURE),
    func("String.toIntOrNull", "kotlin.text.toIntOrNull", STRING, &[], V1_1, Facts::PURE),
    func("buildString(Function1)", "kotlin.text.buildString", None, &[FN1], V1_0, Facts::SCOPE),
    // kotlin: scope functions.
    func("let", "kotlin.let", ANY, &[FN1], V1_0, Facts::SCOPE),
    func("also", "kotlin.also", ANY, &[FN1], V1_1, Facts::RETURNS_RECEIVER),
    func("apply", "kotlin.apply", ANY, &[FN1], V1_0, Facts::RETURNS_RECEIVER),
    func("run", "kotlin.run", ANY, &[FN1], V1_0, Facts::SCOPE),
    func("run(Function0)", "kotlin.run", None, &[FN0], V1_0, Facts::SCOPE),
    func("with", "kotlin.with", None, &[OBJ, FN1], V1_0, Facts::SCOPE),
    func("takeIf", "kotlin.takeIf", ANY, &[FN1], V1_1, Facts::PURE_INLINE),
    func("takeUnless", "kotlin.takeUnless", ANY, &[FN1], V1_1, Facts::PURE_INLINE),
    func("repeat", "kotlin.repeat", None, &[INT, FN1], V1_0, Facts::SCOPE),
    // kotlin: preconditions.
    func("require(Boolean)", "kotlin.require", None, &[BOOL], V1_0, Facts::NONE),
    func("require(Boolean, Function0)", "kotlin.require", None, &[BOOL, FN0], V1_0, Facts::SCOPE),
    func("check(Boolean)", "kotlin.check", None, &[BOOL], V1_0, Facts::NONE),
    func("check(Boolean, Function0)", "kotlin.check", None, &[BOOL, FN0], V1_0, Facts::SCOPE),
    func("requireNotNull(Any)", "kotlin.requireNotNull", None, &[OBJ], V1_0, Facts::NONE),
    func("requireNotNull(Any, Function0)", "kotlin.requireNotNull", None, &[OBJ, FN0], V1_0, Facts::SCOPE),
    func("checkNotNull(Any)", "kotlin.checkNotNull", None, &[OBJ], V1_0, Facts::NONE),
    func("checkNotNull(Any, Function0)", "kotlin.checkNotNull", None, &[OBJ, FN0], V1_0, Facts::SCOPE),
    // kotlin: results.
    func("runCatching", "kotlin.runCatching", ANY, &[FN1], V1_3, Facts::SCOPE),
    func("runCatching(Function0)", "kotlin.runCatching", None, &[FN0], V1_3, Facts::SCOPE),
    func("Result.getOrThrow", "kotlin.getOrThrow", RESULT, &[], V1_3, Facts::NONE),
    // kotlin: pairs.
    StdlibFn {
        id: "Pair",
        kind: CalleeKind::Constructor,
        name: "kotlin.Pair",
        receiver: None,
        params: &[OBJ, OBJ],
        since: V1_0,
        facts: Facts::PURE,
    },
    func("to", "kotlin.to", ANY, &[OBJ], V1_0, Facts::PURE),
];
