//! tests: K10001 declared-return-type-guides-generic-calls
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=718a8e6bcb34c1b3
package p

fun names(): List<String> = listOf()

fun namesFromBlock(): List<String> {
    return listOf()
}

fun nullableNames(): List<String>? = listOf()

fun inferredNames() = listOf("Ada")

fun useInferredNames(): String = inferredNames().first()
