//! expect: none
//! verdict: kotlinc 2.5.0 accept h=e3b79c129833ade3 RETURN_VALUE_NOT_USED@48:39 RETURN_VALUE_NOT_USED@59:15
// Regression for #667: PCLA builder inference covers classpath builders
// (`buildList`, `buildMap`, `sequence`), several builder lambdas in one call,
// and nested builders.

fun classpathBuildList(): List<Int> {
    val xs = buildList {
        add(1)
        add(2)
    }
    return xs
}

fun classpathBuildMap(): Map<String, Int> {
    val m = buildMap {
        put("a", 1)
        put("b", 2)
    }
    return m
}

fun classpathSequence(): Sequence<String> {
    val seq = sequence {
        yield("hello")
        yieldAll(listOf("world"))
    }
    return seq
}

fun <T> twoBuilders(
    first: MutableList<T>.() -> Unit,
    second: MutableList<T>.() -> Unit,
): List<T> {
    val out = mutableListOf<T>()
    out.first()
    out.second()
    return out
}

fun severalBuilderLambdas() {
    val ints: List<Int> = twoBuilders({ add(1) }, { add(2) })
    val mixed: List<Any> = twoBuilders({ add(1) }, { add("two") })
    val targetlessInts = twoBuilders({ add(1) }, { add(2) })
    val targetlessMixed = twoBuilders({ add(1) }, { add("two") })
    val firstInt: Int = targetlessInts[0]
    val firstAny: Any = targetlessMixed[0]
    ints.size + mixed.size + firstInt + firstAny.hashCode()
}

fun nestedBuilders() {
    val flat: List<String> = buildList {
        addAll(buildList { add("inner") })
    }
    val nested: List<List<Int>> = buildList {
        val inner = buildList { add(42) }
        add(inner)
    }
    flat.size + nested.size
}
