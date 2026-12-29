@Target(AnnotationTarget.VALUE_PARAMETER)
annotation class Decl
@Target(AnnotationTarget.TYPE)
annotation class Use

typealias Callback = @Use () -> Unit
typealias SuspendedCallback = @Use suspend () -> Unit
typealias ParameterCallback = (@Use Int) -> Unit
typealias NamedParameter = (@Decl value: @Use Int) -> Unit

@Target(AnnotationTarget.TYPEALIAS, AnnotationTarget.FUNCTION)
annotation class Signature
@Signature typealias DeclaredCallback = @Use () -> Unit
context(value: Int)
@Signature fun callback(): @Use () -> Unit = {}
