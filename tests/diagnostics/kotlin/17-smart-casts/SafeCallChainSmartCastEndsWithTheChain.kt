//! verdict: kotlinc 2.4.20 reject h=f067ea8f72b103dd UNSAFE_CALL@7:13 UNSAFE_CALL@12:13 UNSAFE_CALL@17:14 UNSAFE_CALL@23:10
// A safe-call chain proves `x` non-null for its later links only: not after
// the chain, not in the fallback that runs when a link gave null, not for a
// value the chain never tested, and not past a write in an earlier link.
fun after(x: List<String>?): Int {
    x?.subList(0, 1)?.get(x.size)
    return x.size //~ K12004 after-chain
}

fun fallback(x: List<String>?): Int =
    x?.subList(0, 1)?.indexOf(x.toString())
        ?: x.size //~ K12004 chain-fallback

fun other(x: List<String>?, y: List<String>?): String? =
    x?.subList(0, 1)?.get(
        x.size +
            y.size //~ K12004 untested-value
    )

fun written(s: String?): Int? {
    var x = s
    return x?.compareTo(run { x = null; "" })?.plus(
        x.length //~ K12004 write-in-earlier-link
    )
}
