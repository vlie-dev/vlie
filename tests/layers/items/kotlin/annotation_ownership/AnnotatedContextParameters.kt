@Target(AnnotationTarget.VALUE_PARAMETER)
annotation class Decl
@Target(AnnotationTarget.TYPE)
annotation class Use

context(@Decl plain: Int, @Decl /* before name */ typed: @Use String)
fun parameters() {}

typealias ContextCallback = context(@Use Int) () -> Unit
