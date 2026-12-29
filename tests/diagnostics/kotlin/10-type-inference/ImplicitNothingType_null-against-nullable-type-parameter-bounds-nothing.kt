//! verdict: kotlinc 2.4.20 accept h=c6b3382c91960fbf
//! tests: K10002 null-against-nullable-type-parameter-bounds-nothing
//! expect: none
// A parameter written `T?` already admits `null`, so the argument `null`
// leaves `T` to the call's other constraints instead of inferring `Nothing?`.
fun <T : Any> onlyNullable(value: T?) {}

fun <T> orDefault(value: T?, default: T): T = value ?: default

fun <T> echo(value: T): T = value

class Wrapper<T>(val value: T?) {
    fun with(other: T?): Wrapper<T> = this
}

fun boundedByAny() {
    onlyNullable(null)
}

fun fromTheOtherArgument(): String = orDefault(null, "a")

fun nested(): String = echo(orDefault(null, "b"))

fun libraryFunction(): List<String> = listOfNotNull(null, "a")

fun memberOfExplicitConstruction() {
    Wrapper<String>(null).with(null)
}

class Suite {
    class Nested {
        fun nested(): String = orDefault(null, "c")
    }
}
