//! verdict: kotlinc 2.4.20 reject h=79708f4e17a9bcbc INITIALIZER_TYPE_MISMATCH@16:54 CANNOT_INFER_PARAMETER_TYPE@24:5 ARGUMENT_TYPE_MISMATCH@24:14 CANNOT_INFER_PARAMETER_TYPE@30:15 UNRESOLVED_REFERENCE@30:35 CANNOT_INFER_PARAMETER_TYPE@31:15 UNRESOLVED_REFERENCE@31:36 TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR@41:5 OVERLOAD_RESOLUTION_AMBIGUITY@53:5
// ===== file: JavaRawSelection.java =====
import java.util.List;
public class JavaRawSelection<T> {
    public static List<JavaRawSelection> rawList() { return null; }
}
// ===== file: Use.kt =====
@file:Suppress("INVISIBLE_REFERENCE", "INVISIBLE_MEMBER")

import kotlin.internal.OnlyInputTypes
import kotlin.reflect.KFunction1

// Near-miss for #3096: Java raw type matches `JavaRawSelection<*>` in invariant
// position, NOT a concrete parameterization `JavaRawSelection<String>`.
fun checkRawRejectsConcrete() {
    val typed: MutableList<JavaRawSelection<String>> = JavaRawSelection.rawList()!! //~ K08001
    typed.size
}

// Near-miss for #3042: wrong-arity KFunction1 must not SAM-convert to 0-arg SAM.
fun interface ZeroSam<R> { fun call(): R }
fun <R> takeZero(fn: ZeroSam<R>): R = fn.call()
fun checkWrongArityKFunction(f: KFunction1<Int, String>) {
    takeZero(f) //~ K10004
}

// Near-miss for #3087: star-projected List<*> gives `Any?` element, not `String`.
fun checkStarElementIsAnyNullable(value: Any?) {
    if (value is List<*>) {
        value.mapNotNull { e -> e.length } //~ K12004
        value.mapNotNull { e -> e?.substring(0) } //~ K06004
    }
}

// Near-miss for #3330: `@OnlyInputTypes` rejects widening incomparable inputs to common supertype.
interface Pet
class Cat : Pet
class Dog : Pet
fun <@OnlyInputTypes T> samePet(a: T, b: T): T = a
fun checkOnlyInputTypesNearMiss(c: Cat, d: Dog) {
    samePet(c, d) //~ K10004
}

// Near-miss for #2862: user-defined `@LowPriorityInOverloadResolution` does not deprioritize.
annotation class LowPriorityInOverloadResolution
interface Left
interface Right
class Both : Left, Right
@LowPriorityInOverloadResolution
fun pickFakeLow(x: Left): Int = 1
fun pickFakeLow(x: Right): Int = 2
fun checkUserLowPriorityStaysAmbiguous(b: Both) {
    pickFakeLow(b) //~ K06008
}
