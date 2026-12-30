//! tests: K04002 private-java-field-access-siblings
//! verdict: kotlinc 2.4.20 reject h=23b6262398ab8794 INVISIBLE_REFERENCE@50:38
// ===== file: p/ActionBase.kt =====
package p

open class ActionBase {
    open val action: () -> Int = { 1 }
}
// ===== file: p/ActionHolder.java =====
package p;

public class ActionHolder extends ActionBase {
    private int action;
}
// ===== file: p/PublicHolder.java =====
package p;

import java.util.AbstractMap;
import java.util.Collection;
import java.util.Collections;
import java.util.Map;
import java.util.Set;

public class PublicHolder extends AbstractMap<String, String> {
    private transient Collection<String> values;
    private String secret;

    public Set<Map.Entry<String, String>> entrySet() {
        return Collections.emptySet();
    }
}
// ===== file: q/Siblings.kt =====
package q

import p.ActionHolder
import p.PublicHolder

// Implicit lambda receiver, subclass bare/this access, smart-casted receiver,
// and callable-property invocation all skip inaccessible Java fields when an
// accessible inherited Kotlin property exists.
fun readInLambda(holder: PublicHolder): Boolean = holder.run { values.isEmpty() }

fun readSmartCast(x: Any): Boolean = x is PublicHolder && x.values.isEmpty()

fun callInheritedAction(holder: ActionHolder): Int = holder.action()

class Sub : PublicHolder() {
    fun readBare(): Boolean = values.isEmpty()
    fun readThis(): Boolean = this.values.isEmpty()
    fun readSecret(): String? = this.secret
//                                   ^^^^^^ K04002
}
