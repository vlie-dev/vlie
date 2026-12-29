//! tests: K13006 java-default
//! varies: the superclass has an overload that the delegate doesn't declare, or the Java interface gives the member a body.
//! verdict: kotlinc 2.4.20 reject h=76cbe2079fe4bcc8 MANY_IMPL_MEMBER_NOT_IMPLEMENTED@45:1
// ===== file: Source.java =====
public interface Source {
    int count();

    default int line() { return 0; }
}
// ===== file: Use.kt =====
open class Base {
    open fun count(): Any = 0

    open fun line(): Int = 0

    open fun find(key: String): Int = 0

    open val size: Any = 0

    open val String.tag: Any get() = ""

    open fun String.mark(): Any = ""

    fun String.mark(times: Int): Int = times
}

interface Named {
    fun find(key: Int): String

    val size: Int

    val String.tag: String

    fun String.mark(): String
}

open class OfKotlin(named: Named) : Base(), Named by named {
    fun use(): Int = size + "a".tag.length + "a".mark().length + "a".mark(2)
}

fun overload(value: OfKotlin): Int = value.find("a") + value.find(1).length + value.size

fun extensions(value: OfKotlin): Int = with(value) { "a".tag.length + "a".mark().length + "a".mark(2) }

class OfJava(source: Source) : Base(), Source by source
//    ^^^^^^ K13006 java-default

fun declared(value: OfJava): Int = value.count() + value.line()
