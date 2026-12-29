//! tests: J25023 record-header-through-the-generated-canonical-constructor
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=de1624c5c3a14b08 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@38:40 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@46:29
// A record that declares its canonical constructor in the non-compact form
// gets none generated, so javac checks that constructor's parameters and
// nothing in the header, however the parameter types are written.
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
// ===== file: m/module-info.java =====
module m {
    requires lib;
    exports m.api;
}
// ===== file: m/m/api/Api.java =====
package m.api;

import lib.a.Nullable;
import lib.a.Thing;

public class Api {
    public record Explicit(@Nullable String a, Thing b) {
        public Explicit(String a, lib.a.Thing b) {
        //~^ J25023 record-header-through-the-generated-canonical-constructor
            this.a = a;
            this.b = b;
        }
    }

    public record Varargs(Thing... things) {
        public Varargs(lib.a.Thing... things) {
        //~^ J25023 record-header-through-the-generated-canonical-constructor
            this.things = things;
        }
    }
}
