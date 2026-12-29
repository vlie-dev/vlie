//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=eb46d967dd174e72 compiler.err.abstract.cant.be.instantiated@32:16
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/experimental/SuperBuilder.java =====
package lombok.experimental;
public @interface SuperBuilder { String builderMethodName() default "builder"; String buildMethodName() default "build"; boolean toBuilder() default false; String setterPrefix() default ""; }
// ===== file: p/S.java =====
package p;

import lombok.experimental.SuperBuilder;

@SuperBuilder(toBuilder = true)
class Base {
    int a;
}

@SuperBuilder
class Sub extends Base {
    String b;
}

// @SuperBuilder's builder is abstract, self() and build() with it; the
// concrete BuilderImpl is private, and an abstract class gets no builder().
class U {
    Sub make() {
        return Sub.builder().a(1).b("x").build();
    }

    Object bad() {
        return new Base.BaseBuilder();
//~^ J14008 lombok-super-builder-is-abstract
    }
}
