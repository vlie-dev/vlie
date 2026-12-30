//! expect: none
//! verdict: kotlinc 2.5.0 accept h=ffc8e5416e88c3c8
// RUN_PIPELINE_TILL: CODEGEN
// ISSUE: KT-72036

fun <Failure, Value> progressive(block: Thrower<Failure>.() -> Value) {}

abstract class Thrower<Failure> {
    abstract fun raise(r: Failure): Nothing
}

abstract class Owner {
    abstract fun <Error, A> recover(
        block: Thrower<Error>.() -> A,
        recover: (error: Error) -> A,
    ): A

    fun test() {
        progressive {
            recover<Double, _>(
                block = {
                    raise("")
                },
                recover = {
                    ""
                }
            )
        }
    }
}

/* GENERATED_FIR_TAGS: classDeclaration, functionDeclaration, functionalType, lambdaLiteral, nullableType, stringLiteral,
typeParameter, typeWithExtension */
