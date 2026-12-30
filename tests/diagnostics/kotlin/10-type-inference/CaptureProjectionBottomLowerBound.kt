//! expect: none
//! verdict: kotlinc 2.5.0 accept h=2c792c4037e71746
// RUN_PIPELINE_TILL: CODEGEN
interface Inv<T : CharSequence>

fun <E : CharSequence> id(i: Inv<E>): Inv<E> = i

fun foo1(x: Inv<in String>) {
    val y = id(x) // Should return Inv<in String>
    bar1(y)
}

fun bar1(i: Inv<in String>) {}

fun foo2(x: Inv<in Nothing>) {
    // Inv<out kotlin.CharSequence> is OK here, because it's still a subtype of Inv<in Nothing>
    val y = id(x)
    bar2(y)
}

fun bar2(i: Inv<in Nothing>) {}

/* GENERATED_FIR_TAGS: capturedType, functionDeclaration, inProjection, interfaceDeclaration, localProperty,
outProjection, propertyDeclaration, typeConstraint, typeParameter */
