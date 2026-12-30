//! verdict: kotlinc 2.4.20 reject h=3d743a1866ac33a4 UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE@6:15 UPPER_BOUND_IS_EXTENSION_OR_CONTEXT_FUNCTION_TYPE@7:27
//! varies: annotation before a suspend extension bound and an ordinary function bound
@Target(AnnotationTarget.TYPE)
annotation class A

class Box<T : @A suspend String.() -> Unit> //~ K09012
fun <T> bound() where T : @A suspend String.() -> Unit = Unit //~ K09012
fun <T> plain() where T : @A suspend () -> Unit = Unit
