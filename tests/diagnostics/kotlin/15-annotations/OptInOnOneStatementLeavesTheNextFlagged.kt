//! tests: K15001 other-element-opt-in
//! verdict: kotlinc 2.4.20 reject h=780c5585fa743fc8 OPT_IN_USAGE_ERROR@12:20 OPT_IN_USAGE_ERROR@18:5 OPT_IN_USAGE_ERROR@33:36
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class InternalApi

@InternalApi
fun quote(name: String): String = "[$name]"

fun afterStatement(name: String): String {
    @OptIn(InternalApi::class)
    val first = quote(name)
    return first + quote(name)
    //             ^^^^^^^^^^^ K15001 other-element-opt-in
}

fun besideArgument(name: String): String = name.replace(
    @OptIn(InternalApi::class) quote(name),
    quote(name),
//  ^^^^^^^^^^^ K15001 other-element-opt-in
)

@InternalApi
abstract class Registry {
    fun primary(): String = "primary"
}

@InternalApi
class Marked : Registry()

@OptIn(InternalApi::class)
fun make(): Marked = Marked()

fun throughMarkedClass(): String = make().primary()
//                                 ^^^^^^^^^^^^^^^^ K15001 receiver-class-marker
