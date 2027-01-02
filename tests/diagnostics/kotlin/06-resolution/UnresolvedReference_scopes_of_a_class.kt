//! tests: K06004 scopes-of-a-class
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=9e120ecb2db1b127
// ===== file: scopes/Old.java =====
package scopes;

public class Old {
    public static int count = 1;
    public static int other = 1;
}
// ===== file: scopes/Scopes.kt =====
// A bare name passes over what a class has no access to, and takes the
// declaration further out.
package scopes

class Near
class Far

fun far(): Far = Far()

// A class that isn't inner holds no instance of the one around it.
val size = Far()
fun make(): Far = Far()
class Outer {
    val size = Near()
    fun make(): Near = Near()
    val own: Near = size
    inner class Inner {
        val a: Near = size
        val b: Near = make()
    }
    class Nested {
        val a: Far = size
        val b: Far = make()
        fun c(): Far {
            class Local {
                fun d(): Far = make()
            }
            return Local().d()
        }
    }
    object Single {
        val a: Far = size
    }
}

// The companion of an interface is no scope of a class that implements it,
// and one of a superclass is.
val limit = Far()
val bound = Far()
interface Limited {
    companion object {
        val limit = Near()
    }
}
open class Bounded {
    companion object {
        val bound = Near()
    }
}
class Both : Bounded(), Limited {
    val a: Far = limit
    val b: Near = bound
}

// Nor is what is private in a superclass.
val secret = Far()
val token = Far()
val code = Far()
open class Base {
    private val secret = Near()
    val mine: Near = secret

    companion object {
        private val token = Near()
        val theirs: Near = token
    }
}
open class Sealed {
    private companion object {
        val code = Near()
    }
}
class Derived : Base() {
    val a: Far = secret
    val b: Far = token
}
class Opened : Sealed() {
    val a: Far = code
}

// An extension reaches neither what is private in its receiver nor what an
// enum class has.
val hidden = Far()
fun values(): Far = far()
enum class Color {
    ;

    private val hidden = Near()
    fun all(): Array<Color> = values()
    fun own(): Near = hidden
}
fun Color.read(): Far = hidden
fun Color.list(): Far = values()

// An overload a class declares hides none it inherits.
open class Printer {
    fun print(text: String): Near = Near()
}
class Loud : Printer() {
    fun print(number: Int): Far = Far()
    fun both() {
        val a: Near = print("")
        val b: Far = print(1)
        val c: (String) -> Near = ::print
        val d: (Int) -> Far = ::print
    }
}

// A class's own companion comes before what it inherits from a Java class.
class New : Old() {
    val a: Near = count
    val b: Int = other

    companion object {
        val count = Near()
    }
}
