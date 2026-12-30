//! tests: K01050 annotation-shapes
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f16676430a9ee62e
// A list in brackets and type arguments don't hide what the annotation is on.
@Target(
    AnnotationTarget.CLASS,
    AnnotationTarget.CONSTRUCTOR,
    AnnotationTarget.FIELD,
    AnnotationTarget.PROPERTY_GETTER,
    AnnotationTarget.LOCAL_VARIABLE,
    AnnotationTarget.FUNCTION,
    AnnotationTarget.TYPE,
    AnnotationTarget.TYPE_PARAMETER,
)
annotation class Mark

@Target(
    AnnotationTarget.CLASS,
    AnnotationTarget.CONSTRUCTOR,
    AnnotationTarget.FIELD,
    AnnotationTarget.LOCAL_VARIABLE,
    AnnotationTarget.FUNCTION,
    AnnotationTarget.TYPE,
    AnnotationTarget.TYPE_PARAMETER,
)
annotation class Typed<T>

@[Mark] enum class ListedEnum { X, Y }
@Typed<Int> enum class TypedEnum { X, Y }
enum class Entries { @[Mark] X, @Typed<Int> Y; fun member() = ordinal }

class ListedConstructor @[Mark] constructor(val x: Int)
class TypedConstructor @Typed<Int> constructor(val x: Int)

val listedGetter: Int = 1; @[Mark] get

fun subjects() {
    when (@[Mark] val x = 1) { else -> println(x) }
    when (@Typed<Int> val y = 1) { else -> println(y) }
}

val listedType: @[Mark] (Int) -> Int = { it }
val typedType: @Typed<Int> (Int) -> Int = { it }

interface ListedParameter<@[Mark] out T>
inline fun <@Typed<Int> reified T> typedParameter(): String = T::class.toString()

@[Typed<Int>] fun typedInList() {}
