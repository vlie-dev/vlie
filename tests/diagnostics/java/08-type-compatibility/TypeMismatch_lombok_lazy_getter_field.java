//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=4ee1153a426c7122 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@26:34
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter { boolean lazy() default false; }
// ===== file: p/V.java =====
package p;

import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.atomic.AtomicReference;
import lombok.Getter;

// A lazy getter's field holds an AtomicReference<Object>, which the class
// body reads; the getter returns the declared type.
class V {
    @Getter(lazy = true)
    private final Map<String, Integer> cache = new HashMap<>();

    int use() {
        Object o = cache;
        AtomicReference<Object> r = this.cache;
        Map<String, Integer> m = cache;
//~^ J08001 lombok-lazy-getter-field-is-a-holder
        return getCache().size() + o.hashCode() + r.hashCode();
    }
}
