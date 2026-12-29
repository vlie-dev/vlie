//! tests: J25023 record-header-through-the-generated-canonical-constructor
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=051009c5417e607e compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@43:18
// A component annotation read from a class file applies to the generated
// canonical constructor's parameter as its class file's `@Target` says.
// ===== file: modulepath/auto/pa/Param.java =====
package pa;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

@Documented
@Retention(RetentionPolicy.RUNTIME)
@Target(ElementType.PARAMETER)
public @interface Param {}
// ===== file: modulepath/auto/pa/Field.java =====
package pa;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

@Documented
@Retention(RetentionPolicy.RUNTIME)
@Target(ElementType.FIELD)
public @interface Field {}
// ===== file: m/module-info.java =====
module m {
    requires auto;
    exports q;
}
// ===== file: m/q/Q.java =====
package q;

import pa.Field;
import pa.Param;

public record Q(@Param String a, @Field String b) {}
//~^ J25023 record-header-through-the-generated-canonical-constructor
