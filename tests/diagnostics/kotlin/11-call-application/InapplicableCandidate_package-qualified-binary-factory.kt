//! tests: K11003 package-qualified-binary-factory
//! verdict: kotlinc 2.4.20 reject h=4a2843f3f8152340 CREATING_AN_INSTANCE_OF_ABSTRACT_CLASS@7:41
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun seeded(): kotlin.random.Random = kotlin.random.Random(42)
fun construct(): kotlin.random.Random = kotlin.random.Random() //~ K14031
