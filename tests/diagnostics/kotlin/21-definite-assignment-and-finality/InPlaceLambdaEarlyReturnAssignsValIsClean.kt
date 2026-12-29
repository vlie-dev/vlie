//! verdict: kotlinc 2.4.20 accept h=a746a1ad34a91d0e
//! expect: none
// A return out of a `callsInPlace` lambda leaves the call too, so the code
// after the call is reached only once the lambda has assigned the local.
fun fromFunction(next: Int): Int? {
    val value: Int
    with(next) {
        if (this < 0) return null
        value = this
    }
    return value
}

fun fromOuterLambda(next: Int): Int? = run outer@{
    val value: Int
    run {
        if (next < 0) return@outer null
        value = next
    }
    value
}
