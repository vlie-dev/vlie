//! verdict: kotlinc 2.4.20 reject h=876e9e008c5a36db DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@17:20 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@21:20 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@30:20 DELEGATE_SPECIAL_FUNCTION_MISSING@31:20 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@37:16
//! tests: K16014 nullable-delegate
//! tests: K16016 nullable-delegate
//! tests: K16006 type-argument-mismatch
//! tests: K16014 analysis-continues
//! tests: K16016 analysis-continues
// An extension on a non-null receiver is a function of a nullable delegate
// that doesn't apply. One whose type arguments don't take the delegate is no
// function of it.
import kotlin.reflect.KProperty

class Plain
class Held<T>

operator fun Plain.getValue(owner: Any?, property: KProperty<*>): Int = 1

object Bounded {
    operator fun <T : Any> T.getValue(owner: Any?, property: KProperty<*>): Int = 1

    fun local(present: String, absent: String?) {
        val a: Int by present
        val b: Int by absent //~ K16014
    }

    class Member(absent: String?) {
        val c: Int by absent //~ K16016
    }
}

object Element {
    operator fun <T : Any> Held<T>.getValue(owner: Any?, property: KProperty<*>): Int = 1

    fun local(present: Held<Int>, absent: Held<Int>?, element: Held<Int?>) {
        val a: Int by present
        val b: Int by absent //~ K16014
        val c: Int by element //~ K16006
    }
}

fun local(present: Plain, absent: Plain?) {
    val a: Int by present
    val b: Int by absent //~ K16014
}
