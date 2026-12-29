//! tests: J25023 record-header-through-the-generated-canonical-constructor
//! expect: none
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=1a5dbdec91e65390
// The generated canonical constructor's parameter keeps only the component
// annotations that apply to a parameter, so a `@Documented` annotation for
// fields, methods or record components alone leaks nothing from a header.
// ===== file: lib/module-info.java =====
module lib {
    exports lib.a;
}
// ===== file: lib/lib/a/FieldOnly.java =====
package lib.a;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target(ElementType.FIELD)
public @interface FieldOnly {}
// ===== file: lib/lib/a/MethodOnly.java =====
package lib.a;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target({ElementType.METHOD})
public @interface MethodOnly {}
// ===== file: lib/lib/a/ComponentOnly.java =====
package lib.a;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target(ElementType.RECORD_COMPONENT)
public @interface ComponentOnly {}
// ===== file: m/module-info.java =====
module m {
    requires lib;
    exports m.api;
}
// ===== file: m/m/api/Api.java =====
package m.api;

import lib.a.ComponentOnly;
import lib.a.FieldOnly;
import lib.a.MethodOnly;

public record Api(@FieldOnly String a, @MethodOnly String b, @ComponentOnly String c) {}
