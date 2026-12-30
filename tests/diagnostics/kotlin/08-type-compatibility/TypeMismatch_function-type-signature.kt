//! tests: K08001 function-type-signature
//! verdict: kotlinc 2.4.20 reject h=29e2516f7566bede INITIALIZER_TYPE_MISMATCH@37:42 INITIALIZER_TYPE_MISMATCH@38:44 INITIALIZER_TYPE_MISMATCH@39:49 INITIALIZER_TYPE_MISMATCH@40:42 INITIALIZER_TYPE_MISMATCH@41:36 INITIALIZER_TYPE_MISMATCH@42:43 INITIALIZER_TYPE_MISMATCH@43:35 INITIALIZER_TYPE_MISMATCH@44:47
// `(A) -> B` is `Function1<A, B>`, an extension function type's receiver its
// first parameter, and a class that implements one is a value of it.
import kotlin.reflect.KFunction1

class Printer : (Int) -> String {
    override fun invoke(p: Int): String = ""
}
typealias Handler = (Int) -> String
class Handling : Handler {
    override fun invoke(p: Int): String = ""
}
fun convert(x: Int): String = ""

fun functions(
    f: (Int) -> String,
    extension: Int.(String) -> Boolean,
    asClass: Function1<Int, String>,
    printer: Printer,
    handling: Handling,
) {
    val toClass: Function1<Int, String> = f
    val fromClass: (Int) -> String = asClass
    val anyFunction: Function<String> = f
    val any: Any = f
    val plain: (Int, String) -> Boolean = extension
    val back: Int.(String) -> Boolean = plain
    val fromPrinter: (Int) -> String = printer
    val fromHandling: (Int) -> String = handling
    val literal: (Int) -> String = object : (Int) -> String {
        override fun invoke(p: Int): String = ""
    }
    val reference: KFunction1<Int, String> = ::convert
    val wider: (Int) -> Any = f

    val wrongResult: Function1<Int, Int> = f //~ K08001
    val wrongParameter: (String) -> String = asClass //~ K08001
    val wrongArity: Function2<Int, Int, String> = f //~ K08001
    val wrongExtension: (Int) -> Boolean = extension //~ K08001
    val wrongPrinter: (Int) -> Int = printer //~ K08001
    val wrongHandling: (String) -> String = handling //~ K08001
    val narrower: (Any) -> String = f //~ K08001
    val notReflected: KFunction1<Int, String> = f //~ K08001
}
