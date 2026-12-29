//! tests: K06009 class-name-reaches-its-companion-past-instance-members
//! verdict: kotlinc 2.4.20 accept h=12a34007156a78a6
//! expect: none
// An instance member, a private one too, neither answers a read through the
// class's name nor hides the companion's member of its name.
open class Base { val inherited = 1; fun inheritedFunction() = 1 }
class C(val x: Int, private val hidden: Int, val make: () -> Int) {
    fun f(): Int = x + hidden
    companion object : Base() {
        val x: String = ""
        val hidden: String = ""
        val make: () -> String = { "" }
        fun f(): String = ""
    }
}
fun C.Companion.extension(): String = ""
fun Any.anything(): String = ""
fun property(): String = C.x + C.hidden
fun function(): String = C.f() + C.make()
fun extensions(): String = C.extension() + C.anything()
fun inherited(): Int = C.inherited + C.inheritedFunction()

class Items { companion object : ArrayList<String>() }
fun size(): Int = Items.size

enum class E { A; operator fun invoke() = 1 }
fun entry(): Int = E.A()
