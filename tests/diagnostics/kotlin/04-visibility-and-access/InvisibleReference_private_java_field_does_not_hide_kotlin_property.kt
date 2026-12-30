//! tests: K04002 private-java-field-does-not-hide-kotlin-property
//! verdict: kotlinc 2.4.20 reject h=e58782aff5cc8ed3 INVISIBLE_REFERENCE@53:20 INVISIBLE_REFERENCE@55:19
// ===== file: p/Holder.java =====
package p;

import java.util.AbstractMap;
import java.util.Collection;
import java.util.Collections;
import java.util.Map;
import java.util.Set;

public class Holder extends AbstractMap<String, String> {
    private transient Collection<String> values;
    Set<String> keys;
    private String secret;

    public Set<Map.Entry<String, String>> entrySet() {
        return Collections.emptySet();
    }
}
// ===== file: p/Plain.java =====
package p;

import java.util.Collection;

public class Plain {
    private Collection<String> values;
}
// ===== file: q/Use.kt =====
package q

import p.Holder
import p.Plain
import java.util.AbstractMap
import java.util.TreeMap

// An inaccessible Java field does not hide an accessible Kotlin property of
// the same name, whether accessed explicitly, implicitly, or from bytecode.
fun useExplicit(holder: Holder): Boolean = holder.values.isEmpty()

fun Holder.useImplicit(): Boolean = values.isEmpty()

fun usePackagePrivate(holder: Holder): Boolean = holder.keys.isEmpty()

fun typedValues(holder: Holder): Collection<String> = holder.values

fun useBytecode(map: AbstractMap<String, String>, tree: TreeMap<String, String>): Boolean =
    map.values.isEmpty() && tree.size == 0

// Near misses: an inaccessible Java field with no accessible property of the
// same name still reports K04002.
fun nearMisses(holder: Holder, plain: Plain) {
    val a = holder.secret
//                 ^^^^^^ K04002
    val b = plain.values
//                ^^^^^^ K04002
}
