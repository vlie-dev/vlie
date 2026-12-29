//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e3033d61964d850e
// ===== file: classpath/lib/lib/Chooser.java =====
package lib;

import java.io.Serializable;
import java.util.Collection;
import java.util.List;

public class Chooser {
    public static <T extends Comparable<T> & Serializable> String pick(List<T> values) {
        return "list";
    }

    public static <T extends Comparable<T> & Serializable> Object pick(Collection<T> values) {
        return "collection";
    }
}
// ===== file: Use.kt =====
import java.util.EnumSet
import lib.Chooser

enum class Choice { FIRST, SECOND }

fun copy(values: EnumSet<Choice>): EnumSet<Choice>? =
    EnumSet.copyOf(values)

fun pick(values: List<String>): String? =
    Chooser.pick(values)

fun pickCollection(values: Set<String>): Any? =
    Chooser.pick(values)
