//! verdict: kotlinc 2.4.20 reject h=980e6b3d398cb6e2 OVERLOAD_RESOLUTION_AMBIGUITY@11:42
//! tests: K06008 function-receiver-signature-ambiguity
class Input
interface First
interface Second
class Both : First, Second
@JvmName("firstExtension")
fun ((Input) -> First).select(): Int = 1
@JvmName("secondExtension")
fun ((Input) -> Second).select(): String = ""
fun ambiguous() = { _: Input -> Both() }.select()
//~^ K06008 function-receiver-signature-ambiguity
