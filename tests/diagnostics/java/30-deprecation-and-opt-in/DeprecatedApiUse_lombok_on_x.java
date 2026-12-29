//! xlint: deprecation
//! processors: lombok
//! verdict: javac 27.0.1.1 accept h=b5400a70eaf57e43 compiler.warn.has.been.deprecated@55:15 compiler.warn.has.been.deprecated@57:10 compiler.warn.has.been.deprecated@59:17
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/AccessLevel.java =====
package lombok;
public enum AccessLevel { PUBLIC, MODULE, PROTECTED, PACKAGE, PRIVATE, NONE }
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter {
    AccessLevel value() default AccessLevel.PUBLIC;
    AnyAnnotation[] onMethod() default {};
    boolean lazy() default false;
    @interface AnyAnnotation {}
}
// ===== file: lombok/Setter.java =====
package lombok;
public @interface Setter {
    AccessLevel value() default AccessLevel.PUBLIC;
    AnyAnnotation[] onMethod() default {};
    AnyAnnotation[] onParam() default {};
    @interface AnyAnnotation {}
}
// ===== file: lombok/AllArgsConstructor.java =====
package lombok;
public @interface AllArgsConstructor {
    String staticName() default "";
    AnyAnnotation[] onConstructor() default {};
    AccessLevel access() default AccessLevel.PUBLIC;
    @interface AnyAnnotation {}
}
// ===== file: p/O.java =====
package p;

import lombok.AllArgsConstructor;
import lombok.Getter;
import lombok.Setter;

// onMethod_ and onConstructor_ put @Deprecated on the generated members.
@AllArgsConstructor(onConstructor_ = @Deprecated)
class O {
    @Getter(onMethod_ = @Deprecated)
    int a;

    @Setter(onMethod_ = {@Deprecated})
    int b;
}
// ===== file: p/U.java =====
package p;

class U {
    int go() {
        O o = new O(1, 2);
//~^ J30002 lombok-on-x-annotates-the-member
        o.setB(3);
//~^ J30002 lombok-on-x-annotates-the-member
        return o.getA();
//~^ J30002 lombok-on-x-annotates-the-member
    }
}
