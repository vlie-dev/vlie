//! tests: J25023 record-header-through-the-generated-canonical-constructor
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=b1341d93eba2ea60 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@46:29 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@46:48 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@46:58 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@51:27 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@57:32 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@59:39
// javac checks a record's header through the canonical constructor it
// generates, implicit or compact: each component's type and each of its
// `@Documented` annotations that applies to a parameter, a missing
// `@Target` included.
// ===== file: lib/module-info.java =====
module lib {
    exports lib.a;
}
// ===== file: lib/lib/a/Thing.java =====
package lib.a;

public class Thing {}
// ===== file: lib/lib/a/Nullable.java =====
package lib.a;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target({ElementType.PARAMETER, ElementType.FIELD, ElementType.METHOD})
public @interface Nullable {}
// ===== file: lib/lib/a/Untargeted.java =====
package lib.a;

import java.lang.annotation.Documented;

@Documented
public @interface Untargeted {}
// ===== file: m/module-info.java =====
module m {
    requires lib;
    exports m.api;
}
// ===== file: m/m/api/Api.java =====
package m.api;

import lib.a.Nullable;
import lib.a.Thing;
import lib.a.Untargeted;

public class Api {
    public record Implicit(@Nullable String a, Thing b, @Untargeted int c) {}
    //~^ J25023 record-header-through-the-generated-canonical-constructor
    //~^^ J25023 record-header-through-the-generated-canonical-constructor
    //~^^^ J25023 record-header-through-the-generated-canonical-constructor

    public record Compact(Thing thing) {
    //~^ J25023 record-header-through-the-generated-canonical-constructor
        public Compact {
        }
    }

    public record NotCanonical(Thing a, String b) {
    //~^ J25023 record-header-through-the-generated-canonical-constructor
        public NotCanonical(String b, Thing a) {
        //~^ J25023 record-header-through-the-generated-canonical-constructor
            this(a, b);
        }
    }
}
