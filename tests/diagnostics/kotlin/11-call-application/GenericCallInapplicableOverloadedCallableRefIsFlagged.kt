//! tests: K11003 generic-call-inapplicable-overloaded-callable-ref
//! verdict: kotlinc 2.4.20 reject h=5f0a7d510b3a4ab9 CANNOT_INFER_PARAMETER_TYPE@9:11 NONE_APPLICABLE@9:25
class Registry {
    fun lookup(x: Int): String = x.toString()
    fun lookup(x: Boolean): String = x.toString()
}

fun bad(names: List<String>, registry: Registry) {
    names.map(registry::lookup)
    //~^ K11003
}
