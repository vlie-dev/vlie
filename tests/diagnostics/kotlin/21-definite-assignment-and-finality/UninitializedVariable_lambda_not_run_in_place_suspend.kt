//! varies: a suspend lambda of a member, beside a `lateinit` local
//! tests: K21001 lambda-not-run-in-place
//! verdict: kotlinc 2.4.20 reject h=e892d653186923a8 UNINITIALIZED_VARIABLE@15:12
interface Requester { suspend fun perform(callback: suspend () -> Unit) }

suspend fun readLateinit(requester: Requester): String {
    lateinit var result: String
    requester.perform { result = "ready" }
    return result
}

suspend fun readOrdinary(requester: Requester): String {
    var result: String
    requester.perform { result = "ready" }
    return result //~ K21001
}
