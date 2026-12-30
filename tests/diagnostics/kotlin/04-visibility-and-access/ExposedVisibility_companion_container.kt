//! verdict: kotlinc 2.4.20 reject h=c6af15b9e2f666c0 EXPOSED_PARAMETER_TYPE@8:14 EXPOSED_PARAMETER_TYPE@9:25 EXPOSED_FUNCTION_RETURN_TYPE@10:19 EXPOSED_FUNCTION_RETURN_TYPE@11:19 EXPOSED_FUNCTION_RETURN_TYPE@14:23 EXPOSED_PARAMETER_TYPE@18:33
private class Secret
internal class Module

open class Base {
    protected class Nested
    protected fun same(n: Nested) {}
    fun leak(n: Nested) {} //~ K04001 protected-type-in-a-public-member
    internal fun module(n: Nested) {} //~ K04001 protected-type-in-an-internal-member
    protected fun hidden(): Module? = null //~ K04001 internal-type-in-a-protected-member
    protected fun secret(): Secret? = null //~ K04001 private-type-in-a-protected-member

    class Other {
        protected fun unrelated(): Nested? = null //~ K04001 unrelated-container
    }

    companion object {
        protected fun companion(n: Nested) {} //~ K04001 companion-container
    }

    protected class Inner {
        protected fun deeper(n: Nested) {}
        fun inside(n: Nested) {}
        internal fun module(n: Module) {}
    }

    protected constructor(n: Nested)
    constructor()
}
