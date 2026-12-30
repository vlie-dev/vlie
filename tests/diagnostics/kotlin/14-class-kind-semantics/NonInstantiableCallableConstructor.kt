//! verdict: kotlinc 2.4.20 reject h=c474871ba75f78a5 SEALED_CLASS_CONSTRUCTOR_CALL@5:22 CREATING_AN_INSTANCE_OF_ABSTRACT_CLASS@9:22
abstract class Abstract public constructor()
sealed class Closed protected constructor() {
    fun reference() {
        val sealed = ::Closed //~ K14032
    }
}
fun reference() {
    val abstract = ::Abstract //~ K14031
}
