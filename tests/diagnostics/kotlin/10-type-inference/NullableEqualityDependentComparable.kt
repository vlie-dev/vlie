//! expect: none
//! verdict: kotlinc 2.5.0 accept h=40e26183391e5ad9 RETURN_VALUE_NOT_USED@15:27
// RUN_PIPELINE_TILL: CODEGEN
// ISSUE: KT-69159
interface MyExpression<F>

fun <E> getElement(f: MyExpression<E>): E = TODO()

class MyMin<T1, in S1 : T1?> : MyExpression<T1?>

fun <T2 : Comparable<T2>, S2 : T2?> MyExpression<in S2>.min(): MyMin<T2, S2> = TODO()

fun foo(x: MyExpression<String>) {
    getElement(x.min())!!
    getElement(x.min())!!.length
}

/* GENERATED_FIR_TAGS: checkNotNullCall, classDeclaration, funWithExtensionReceiver, functionDeclaration, in,
inProjection, interfaceDeclaration, nullableType, typeConstraint, typeParameter */
