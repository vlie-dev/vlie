//! expect: none
//! verdict: kotlinc 2.5.0 accept h=71d954a1c3564507
// RUN_PIPELINE_TILL: CODEGEN

class X<S> {
    fun <T : S> foo(): T = TODO()
}

fun test(x: X<Number>) {
    val y = x.foo() as Int
}

fun <S, D: S> g() {
    fun <T : S> foo(): T = TODO()

    val y = foo() as Int

    val y2 = foo() as D
}

/* GENERATED_FIR_TAGS: asExpression, classDeclaration, functionDeclaration, intersectionType, localFunction,
localProperty, nullableType, propertyDeclaration, typeConstraint, typeParameter */
