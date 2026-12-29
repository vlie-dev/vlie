//! verdict: kotlinc 2.4.20 accept h=446dcb4ba0873f78
//! tests: K46001 inherited-any-member
//! expect: none
// Kotlin reads `java.lang.Object` as `Any`, so the `toString` that a Java
// class or a class of a library inherits from it returns a `String`, not a
// platform type.
import java.util.Random
import java.util.concurrent.Executor
import kotlin.reflect.KClassifier

fun libraryInterface(value: KClassifier): String = value.toString()

fun libraryClass(value: Lazy<Int>): String = value.toString()

fun javaInterface(value: Executor): String = value.toString()

fun javaClass(value: Random): String = value.toString()

fun others(value: Random, other: Any?): Boolean {
    val code: Int = value.hashCode()
    return value.equals(other) && code == 0
}
