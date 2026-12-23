// ===== file: j/Tasks.java =====
package j;

public class Tasks {
    public static void submit(Runnable task) {}
    public static void order(java.util.Comparator<String> order) {}
    public static void each(kotlin.jvm.functions.Function1<String, kotlin.Unit> action) {}
}
// ===== file: k/SamConversion.kt =====
package k

import j.Tasks

fun interface Check {
    fun test(value: String): Boolean
}

fun check(c: Check): Boolean = c.test("x")

fun zeroParameters() {
    Tasks.submit { }
}

fun explicitlyTyped() {
    Tasks.order { a: String, b: String -> a.length - b.length }
}

fun implicitlyTyped() {
    Tasks.order { a, b -> a.compareTo(b) }
}

fun funInterface(): Boolean = check { value: String -> value.isEmpty() }

fun implicitParameter(): Boolean = check { it.isEmpty() } && check { true }

fun functionClass() {
    Tasks.each { value -> value.compareTo("x") }
}
