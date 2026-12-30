//! tests: K12004 nested-result-sequence-map-not-null
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e238a7cfea45afa4
//! language-version: 2.2
//! varies: a nested generic callback result in Sequence.mapNotNull followed by flatMap
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Plugin(val dependencies: List<String>)

fun Plugin.required(include: (String) -> Boolean) = dependencies.filter(include)

fun load(name: String): Result<Plugin> = Result.success(Plugin(listOf(name)))

fun requiredNames(names: List<String>) = names.asSequence()
    .mapNotNull { runCatching { load(it).getOrNull() }.getOrNull() }
    .flatMap { plugin -> plugin.required { it.isNotEmpty() } }
    .toSet()
