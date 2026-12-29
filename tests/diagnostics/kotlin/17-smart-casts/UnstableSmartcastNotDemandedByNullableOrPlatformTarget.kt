//! verdict: kotlinc 2.4.20 reject h=8194ae47af59f9ea SMARTCAST_IMPOSSIBLE@30:22 ARGUMENT_TYPE_MISMATCH@43:46 SMARTCAST_IMPOSSIBLE@44:26 SMARTCAST_IMPOSSIBLE@79:44 SPREAD_OF_NULLABLE@81:24 SMARTCAST_IMPOSSIBLE@81:25 SMARTCAST_IMPOSSIBLE@82:41 SMARTCAST_IMPOSSIBLE@84:71 SMARTCAST_IMPOSSIBLE@85:68
//! varies: positional-defaults-sam-lambdas-varargs-and-invoke
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: q/J.java =====
package q;
import java.util.concurrent.Callable;
public class J {
    public static class Provider<T> {}
    public static <T> Provider<T> provider(Callable<? extends T> c) { return null; }
    public static class Property<T> {
        public void convention(Provider<? extends T> p) {}
    }
    public static void acceptVararg(String... values) {}
}
// ===== file: r14/Use.kt =====
package r14
import q.J
import java.util.concurrent.Callable
import java.util.function.Supplier

interface Resp<T> { val data: T? }

fun <T> checkEquals(expected: T, actual: T, message: String? = null) {}
fun checkNonNull(value: Any, message: String? = null) {}

fun positionalDefaultCall(e: Resp<*>, r: Resp<*>) {
    if (r.data != null) {
        checkEquals(e.data, r.data)
        checkNonNull(r.data) //~ K17004 interface-property
    }
}

class Ext { val name: String? = null }
class Holder { val client: Ext by lazy { Ext() } }

fun kotlinProvider(block: () -> String) {}

fun lambdaTargets(h: Holder, p: J.Property<String>) {
    if (h.client.name != null) {
        p.convention(J.provider { h.client.name })
        val c: Callable<String> = Callable { h.client.name }
        val s: Supplier<String> = Supplier { h.client.name } //~ K12001
        kotlinProvider { h.client.name } //~ K17003 non-null-lambda-return
        println(c.call() + s.get())
    }
}

typealias Check<T> = (T) -> Boolean
class Rule(val check: Check<Any?>, val strict: Check<Any>)

fun takeVararg(vararg xs: String?) {}
fun takeStrictVararg(vararg xs: String) {}
fun takeNestedArrayVararg(vararg xs: Array<String>?) {}
fun takeStrictNestedArrayVararg(vararg xs: Array<String>) {}

class Validator {
    var typedValue: Any? = null
    var name: String? = null
    var arr: Array<String>? = null
    fun failed(rules: List<Rule>) =
        rules.filter { typedValue != null && !it.check(typedValue) }
    fun clean(rule: Rule): Boolean {
        if (name != null) {
            J.acceptVararg(name)
            takeVararg(name)
        }
        if (arr != null) {
            takeNestedArrayVararg(arr)
        }
        if (typedValue != null) {
            val a = rule.check(typedValue)
            val b = rule.check.invoke(typedValue)
            return a && b
        }
        return false
    }
    fun strictRejects(rule: Rule): Boolean {
        if (name != null) takeStrictVararg(name) //~ K17001 non-null-parameter
        if (arr != null) {
            takeVararg(*arr) //~ K17001 non-null-parameter
            takeStrictNestedArrayVararg(arr) //~ K17001 non-null-parameter
        }
        val explicitStrict = typedValue != null && rule.strict.invoke(typedValue) //~ K17001 non-null-parameter
        return explicitStrict && typedValue != null && rule.strict(typedValue) //~ K17001 non-null-parameter
    }
}
