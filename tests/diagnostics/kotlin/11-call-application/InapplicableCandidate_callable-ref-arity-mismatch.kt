//! tests: K11003 callable-ref-arity-mismatch
//! tests: K11003 callable-ref-bound-mismatch
//! tests: K11003 callable-ref-inapplicable
//! tests: K11003 callable-ref-none-applicable
//! tests: K11003 callable-ref-overloaded-arg-mismatch
//! tests: K11003 callable-ref-overloaded-mismatch
//! tests: K11003 callable-ref-property-mismatch
//! tests: K11003 callable-ref-reflection-invariance-mismatch
//! tests: K11003 callable-ref-reflection-kind-mismatch
//! tests: K11003 callable-ref-reflection-mutability-mismatch
//! tests: K11003 callable-ref-unbound-mismatch
//! verdict: kotlinc 2.4.20 reject h=d4e59fab30699d23 INAPPLICABLE_CANDIDATE@35:17 NONE_APPLICABLE@37:5 NONE_APPLICABLE@39:5 OVERLOAD_RESOLUTION_AMBIGUITY@39:22 INAPPLICABLE_CANDIDATE@41:15 INAPPLICABLE_CANDIDATE@43:23 INAPPLICABLE_CANDIDATE@45:17 INAPPLICABLE_CANDIDATE@47:18 INAPPLICABLE_CANDIDATE@49:23 INAPPLICABLE_CANDIDATE@51:26 CANNOT_INFER_PARAMETER_TYPE@53:10 INAPPLICABLE_CANDIDATE@53:19 CANNOT_INFER_PARAMETER_TYPE@55:10 INAPPLICABLE_CANDIDATE@55:17 NONE_APPLICABLE@57:33
import kotlin.reflect.KFunction1
import kotlin.reflect.KMutableProperty1
import kotlin.reflect.KProperty1

class Box(val value: Int, var mutableValue: Int)

fun takeIntFn(f: (Int) -> Int): Int = f(1)
fun take(f: (Int) -> Int): Int = f(1)
fun take(f: (String) -> Int): Int = f("")
fun takeBoolOrChar(f: (Boolean) -> Int): Int = f(true)
fun takeBoolOrChar(f: (Char) -> Int): Int = f('a')
fun takeTwo(f: (Int, Int) -> Int): Int = f(1, 2)
fun takeKProp(f: KProperty1<Box, Int>): Int = 0
fun takeKFn(f: KFunction1<Box, Int>): Int = 0
fun takeKMutProp(f: KMutableProperty1<Box, Int>): Int = 0
fun takeKMutPropAny(f: KMutableProperty1<Box, Any>): Int = 0
fun takeStr(s: String): Int = s.length
fun boolFn(b: Boolean): Int = 0
fun over(i: Int): Int = i
fun over(s: String): String = s

fun test(list: List<String>, s: String) {
    takeIntFn(::takeStr)
    //~^ K11003 callable-ref-inapplicable
    take(::boolFn)
    //~^ K11003 callable-ref-none-applicable
    takeBoolOrChar(::over)
    //~^ K11003 callable-ref-overloaded-arg-mismatch
    takeTwo(::boolFn)
    //~^ K11003 callable-ref-arity-mismatch
    takeIntFn(String::length)
    //~^ K11003 callable-ref-property-mismatch
    takeKProp(::takeStr)
    //~^ K11003 callable-ref-reflection-kind-mismatch
    takeKFn(Box::value)
    //~^ K11003 callable-ref-reflection-kind-mismatch
    takeKMutProp(Box::value)
    //~^ K11003 callable-ref-reflection-mutability-mismatch
    takeKMutPropAny(Box::mutableValue)
    //~^ K11003 callable-ref-reflection-invariance-mismatch
    list.map(Int::inc)
    //~^ K11003 callable-ref-unbound-mismatch
    list.map(s::get)
    //~^ K11003 callable-ref-bound-mismatch
    val x: (Boolean) -> Int = ::over
    //~^ K11003 callable-ref-overloaded-mismatch
}
