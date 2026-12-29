//! tests: K10006 function-type-overload-beats-a-vararg-of-a-fun-interface
//! verdict: kotlinc 2.4.20 reject h=68daf9f4aadb568c CANNOT_INFER_VALUE_PARAMETER_TYPE@27:23
package p

fun interface Check<T> {
    fun check(value: T): Any?
}

fun take(block: (String) -> Any?) {}

fun take(vararg checks: Check<Int>) {}

fun interface Named {
    fun name(value: Int): Any?
}

fun untyped(block: Any) {}

fun untyped(vararg names: Named) {}

fun use() {
    take({ value -> value.length })
    take(block = { value -> value.length })
}

fun nearMiss() {
    untyped(block = { value -> null })
                   // ^ K10006
}
