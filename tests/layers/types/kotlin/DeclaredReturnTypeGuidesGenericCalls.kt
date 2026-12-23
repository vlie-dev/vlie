package p

fun names(): List<String> = listOf()

fun namesFromBlock(): List<String> {
    return listOf()
}

fun nullableNames(): List<String>? = listOf()

fun inferredNames() = listOf("Ada")

fun useInferredNames(): String = inferredNames().first()
