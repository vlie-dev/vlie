//! tests: J30002 use-of-a-deprecated-annotation-element
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=c3cf88227ae0289f compiler.warn.has.been.deprecated@27:10 compiler.warn.has.been.deprecated@31:10 compiler.warn.has.been.deprecated@35:10
// javac resolves each element name of an annotation and checks its
// deprecation (`Annotate.attributeAnnotationNameValuePair`): at the name,
// or at the value where `value =` is left out. An element that isn't
// deprecated, and one of an annotation interface this outermost class
// declares, report nothing.
// ===== file: p/Ann.java =====
package p;

public @interface Ann {
    @Deprecated
    int value() default 0;

    @Deprecated
    String name() default "";

    int size() default 0;
}
// ===== file: q/Use.java =====
package q;

import p.Ann;

class Use {
    @Ann(value = 1, size = 2)
    //~^ J30002 use-of-a-deprecated-annotation-element
    void named() {}

    @Ann(2)
    //~^ J30002 use-of-a-deprecated-annotation-element
    void elided() {}

    @Ann(name = "x")
    //~^ J30002 use-of-a-deprecated-annotation-element
    void other() {}

    @Ann(size = 3)
    void plain() {}

    @Own(1)
    void own() {}

    @interface Own {
        @Deprecated
        int value();
    }
}
