//! verdict: kotlinc 2.5.0 reject h=be97b4f26b89114f DATA_CLASS_OVERRIDE_CONFLICT@6:1 DATA_CLASS_OVERRIDE_DEFAULT_VALUES@6:1 UNRESOLVED_REFERENCE@11:5
open class Base {
    fun copy(x: Int): Base = this
}

data class Derived(val x: Int) : Base()
//~^ K14033 later-error
//~^^ K14034

fun after() {
    missing() //~ K06004
}
