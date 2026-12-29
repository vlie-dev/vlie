//! tests: J06005 lombok-singular-constructor-method-and-super-builders-resolve
//! processors: lombok
//! expect: none
//! verdict: javac 27.0.1.1 accept h=78a7606e16d576d7
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Builder.java =====
package lombok;
public @interface Builder {
    @interface Default {}
    String builderMethodName() default "builder";
    String buildMethodName() default "build";
    String builderClassName() default "";
    boolean toBuilder() default false;
    AccessLevel access() default AccessLevel.PUBLIC;
    String setterPrefix() default "";
}
// ===== file: lombok/Singular.java =====
package lombok;
public @interface Singular { String value() default ""; boolean ignoreNullCollections() default false; }
// ===== file: lombok/experimental/SuperBuilder.java =====
package lombok.experimental;
public @interface SuperBuilder {
    String builderMethodName() default "builder";
    String buildMethodName() default "build";
    boolean toBuilder() default false;
    String setterPrefix() default "";
}
// ===== file: p/Sing.java =====
package p;

import java.util.List;
import java.util.Map;
import java.util.Set;
import lombok.Builder;
import lombok.Singular;

@Builder
class Sing {
    @Singular List<String> names;
    @Singular("entry") Map<String, Integer> entries;
    @Singular Set<Long> ids;
    @Singular List<String> categories;
}
// ===== file: p/OnCtor.java =====
package p;

import lombok.Builder;

class OnCtor {
    final int a;

    @Builder(builderMethodName = "make", buildMethodName = "done", builderClassName = "Maker", setterPrefix = "with")
    OnCtor(int a) {
        this.a = a;
    }
}
// ===== file: p/OnStatic.java =====
package p;

import lombok.Builder;

class OnStatic {
    @Builder(builderMethodName = "factory")
    static OnStatic of(String name, int n) {
        return new OnStatic();
    }
}
// ===== file: p/Parent.java =====
package p;

import lombok.experimental.SuperBuilder;

@SuperBuilder(toBuilder = true)
class Parent {
    int a;
}
// ===== file: p/Child.java =====
package p;

import lombok.experimental.SuperBuilder;

@SuperBuilder(toBuilder = true)
class Child extends Parent {
    String b;
}
// ===== file: p/Use.java =====
package p;

import java.util.List;
import java.util.Map;

class Use {
    static Object run() {
        Sing s = Sing.builder()
                .name("a").names(List.of("b")).clearNames()
                .entry("k", 1).entries(Map.of("j", 2)).clearEntries()
                .id(3L).clearIds()
                .category("c")
                .build();
        OnCtor c = OnCtor.make().withA(1).done();
        OnStatic o = OnStatic.factory().name("n").n(2).build();
        Child child = Child.builder().a(1).b("x").build();
        Parent parent = child.toBuilder().a(2).build();
        return "" + s + c + o + parent;
    }
}
