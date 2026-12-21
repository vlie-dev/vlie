class Pair<A, B : Number>(val first: A, val second: B)

fun f(): Pair<String, String>? = null
                   // ^^^^^^ K09006
