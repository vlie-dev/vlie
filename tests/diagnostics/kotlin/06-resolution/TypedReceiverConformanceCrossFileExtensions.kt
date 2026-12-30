//! verdict: kotlinc 2.5.0 accept h=c21f5b4fc912a727
//! at: K46001@31:22 K46001@31:40
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Api.java =====
package library;
public class Api {
    public static class Item {}
    public static java.util.List<Item> items() { return java.util.Collections.emptyList(); }
}
// ===== file: library/Declarations.kt =====
package library
import kotlin.reflect.KClass
class Box
val Box?.tag: Int get() = 1
val Api.Item.flag: Boolean get() = true
interface DslMixin {
    val KClass<*>.decl: Int get() = 0
    val KClass<*>.raw: Int get() = 0
}
class Dsl : DslMixin
// ===== file: Use.kt =====
package probe
import library.Api
import library.Box
import library.Dsl
import library.tag
import library.flag
fun nullable(box: Box?) = box.tag
fun javaElements() = Api.items().any { it.flag }
fun inherited(dsl: Dsl) = with(dsl) { String::class.decl + String::class.raw }
