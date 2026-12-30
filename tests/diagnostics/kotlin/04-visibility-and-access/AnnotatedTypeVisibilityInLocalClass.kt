@Target(AnnotationTarget.TYPE)
annotation class Mark
private class Hidden
fun expose(value: @Mark Hidden) {} //~ K04001
class Outer {
    private class Outer
}
fun local() {
    class Local {
        private val value: @Mark Outer.Outer? = null //~ K04004
    }
}

@Target(AnnotationTarget.TYPE)
annotation class TypeTag(val type: kotlin.reflect.KClass<*>)
fun annotationOnly(x: (@TypeTag(Array<Hidden>::class) Int) -> Unit) {}
