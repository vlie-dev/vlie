//! verdict: kotlinc 2.4.20 reject h=b0829c8993e4a6e2 OVERLOAD_RESOLUTION_AMBIGUITY@44:31
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: lib/Convert.kt =====
package lib

class Context {
    val metavar: String = "value"
}

interface Option<AllT, EachT, ValueT>

typealias NullableOption<EachT, ValueT> = Option<EachT?, EachT, ValueT>
typealias RawOption = NullableOption<String, String>
typealias ValueConverter<InT, ValueT> = Context.(InT) -> ValueT

fun option(name: String): RawOption = null!!

inline fun <InT : Any, ValueT : Any> NullableOption<InT, InT>.convert(
    metavar: String,
    help: String? = null,
    crossinline conversion: ValueConverter<InT, ValueT>,
): NullableOption<ValueT, ValueT> = convert({ metavar }, help, conversion)

inline fun <InT : Any, ValueT : Any> NullableOption<InT, InT>.convert(
    noinline metavar: Context.() -> String = { this.metavar },
    help: String? = null,
    crossinline conversion: ValueConverter<InT, ValueT>,
): NullableOption<ValueT, ValueT> = null!!
inline fun <OutT> Option<Boolean, Boolean, Boolean>.convert(
    crossinline conversion: Context.(Boolean) -> OutT,
): Option<OutT, Boolean, Boolean> = null!!
fun RawOption.render(prefix: String = "", block: (String) -> String): String = prefix
fun RawOption.render(width: Int = 0, block: (String) -> String): String = block("")
// ===== file: Probe.kt =====
import lib.NullableOption
import lib.convert
import lib.option
import lib.render

val a = option("--l").convert { it.uppercase() }
val converted: NullableOption<String, String> = a

val ambiguous = option("--m").render { text: String -> text } //~ K06008 equally-specific-extensions
