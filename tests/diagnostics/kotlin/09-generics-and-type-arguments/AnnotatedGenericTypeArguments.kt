//! verdict: kotlinc 2.4.20 reject h=296678f2c182c5af UPPER_BOUND_VIOLATED@8:24 WRONG_NUMBER_OF_TYPE_ARGUMENTS@9:20 TYPE_ARGUMENTS_NOT_ALLOWED@10:27 UPPER_BOUND_VIOLATED@12:21
//! varies: annotated classifiers and type arguments in signatures
import kotlin.reflect.KClass

@Target(AnnotationTarget.TYPE)
annotation class A

fun klass(k: @A KClass<@A String?>) {} //~ K09013
fun arity(m: @A Map<Int>) {} //~ K09002
fun <T> nonGeneric(m: @A T<Int>) {} //~ K09003
class Holder<T : Number>
fun bound(): Holder<@A String>? = null //~ K09006
fun accepted(k: @A KClass<@A String>, m: @A Map<Int, String>) {}
