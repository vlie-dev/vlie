//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=58045736fc22f5dc compiler.err.report.access@28:24 compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@33:19
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/experimental/SuperBuilder.java =====
package lombok.experimental;
public @interface SuperBuilder { String builderMethodName() default "builder"; String buildMethodName() default "build"; boolean toBuilder() default false; String setterPrefix() default ""; }
// ===== file: p/S.java =====
package p;

import lombok.experimental.SuperBuilder;

@SuperBuilder
class Base {
    int a;
}

@SuperBuilder
abstract class Abs {
    int c;
}

// @SuperBuilder's BuilderImpl is a private class of its class, and an
// abstract class gets no builder() at all.
class U {
    Object impl() {
        return new Base.BaseBuilderImpl();
//~^ J04001 lombok-super-builder-impl-is-private
    }

    Object abs() {
        return Abs.builder();
//~^ J06005 lombok-abstract-super-builder-has-no-builder-method
    }
}
