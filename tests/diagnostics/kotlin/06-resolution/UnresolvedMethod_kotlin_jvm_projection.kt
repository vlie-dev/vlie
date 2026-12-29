//! tests: J06005 kotlin-jvm-projection
//! kotlin-module-name: main
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8def928ca4ae43e6
// ===== file: k/Util.kt =====
package k

fun twice(x: Int): Int = x * 2
val limit: Int = 3
var counter: Int = 0
const val MAX = 5
@JvmOverloads
fun pad(s: String, width: Int = 4, fill: Char = ' '): String = s
fun transform(f: (Int) -> Int): Int = f(1)
fun names(): List<String> = listOf("a")
fun log(s: String) {}
fun maybe(): Int? = null
// ===== file: k/Strings.kt =====
@file:JvmName("Strings")
package k

fun shout(s: String): String = s
// ===== file: k/Box.kt =====
package k

class Box(var name: String, val isOpen: Boolean, val count: Int?) {
    @JvmName("fetch")
    fun get(): String = name
    lateinit var tag: String
}

object Registry {
    fun register(n: String) {}
    @JvmStatic fun make(): Registry = this
}

class Outer {
    companion object {
        @JvmField val METHOD_NAME = "m"
        const val LIMIT = 2
        @JvmStatic fun create(): Outer = Outer()
        fun plain(): Int = 1
    }
}
// ===== file: j/Main.java =====
package j;

import static k.Outer.METHOD_NAME;

import java.util.List;
import k.Box;
import k.Outer;
import k.Registry;
import k.Strings;
import k.UtilKt;

class Main {
    int facade() {
        int doubled = UtilKt.twice(3) + 1;
        int limit = UtilKt.getLimit() + UtilKt.MAX;
        UtilKt.setCounter(UtilKt.getCounter() + 1);
        String a = UtilKt.pad("a");
        String b = UtilKt.pad("b", 2);
        String c = UtilKt.pad("c", 2, '-');
        int applied = UtilKt.transform(x -> x + 1);
        List<String> names = UtilKt.names();
        UtilKt.log("done");
        Integer maybe = UtilKt.maybe();
        return doubled + limit + applied + names.size() + Strings.shout(a + b + c).length();
    }

    String box(Box box) {
        box.setName("x");
        boolean open = box.isOpen();
        Integer count = box.getCount();
        box.setTag(box.getTag());
        return box.getName() + box.fetch() + open + count;
    }

    Object objects() {
        Registry.INSTANCE.register("a");
        Registry made = Registry.make();
        Outer outer = Outer.create();
        Outer viaCompanion = Outer.Companion.create();
        int plain = Outer.Companion.plain() + Outer.LIMIT;
        Class<?> companionClass = Outer.Companion.getClass();
        return METHOD_NAME + "()" + made + outer + viaCompanion + plain + companionClass;
    }
}
