//! tests: K11003 implicit-receiver-function-property-tower
//! verdict: kotlinc 2.4.21 accept h=22ec921963b2ebcb
//! language-version: 2.0
//! expect: none
class Top

class Near

class Holder {
    val pick: String.(Int) -> Near = { Near() }
    val apply2: String.((Int) -> Int) -> Near = { Near() }
    val narrow: String.(String) -> Near = { Near() }
    val maybe: (String.(Int) -> Near)? = null
}

class Members {
    fun String.pick(n: Int): Top = Top()
}

fun String.pick(n: Int): Top = Top()

fun String.apply2(seed: Int, step: (Int) -> Int): Top = Top()

fun String.narrow(n: Int): Top = Top()

fun String.maybe(n: Int): Top = Top()

fun beatsApplicableTopLevel(holder: Holder) {
    with(holder) { val r: Near = "x".pick(1) }
}

fun takesLambdaArgument(holder: Holder) {
    with(holder) { val r: Near = "x".apply2 { it + 1 } }
}

fun safeCall(holder: Holder, text: String?) {
    with(holder) { val r: Near? = text?.pick(1) }
}

fun Holder.throughExtensionReceiver() {
    val r: Near = "x".pick(1)
}

fun unfitPropertyLeavesExtension(holder: Holder) {
    with(holder) { val r: Top = "x".narrow(1) }
}

fun nullablePropertyLeavesExtension(holder: Holder) {
    with(holder) { val r: Top = "x".maybe(1) }
}

fun nearerMemberExtensionWins(holder: Holder, members: Members) {
    with(holder) { with(members) { val r: Top = "x".pick(1) } }
}

fun nearerPropertyWins(holder: Holder, members: Members) {
    with(members) { with(holder) { val r: Near = "x".pick(1) } }
}

fun localFunctionWins(holder: Holder) {
    with(holder) {
        fun String.pick(n: Int): Top = Top()
        val r: Top = "x".pick(1)
    }
}
