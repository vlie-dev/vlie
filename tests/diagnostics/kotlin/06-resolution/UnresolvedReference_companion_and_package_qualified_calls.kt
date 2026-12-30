//! verdict: kotlinc 2.4.20 accept h=da42f5402b1b665d
//! tests: K06004 companion-and-package-qualified-calls
//! expect: none
package forms

fun top(): Int = 1

open class Helper {
    fun inherited(): Int = 1
}

class C {
    companion object : Helper() {
        fun own(): Int = 1
    }

    fun calls(): Int {
        val a: Int = own()
        val b: Int = inherited()
        val c: Int = forms.top()
        return a + b + c
    }
}
