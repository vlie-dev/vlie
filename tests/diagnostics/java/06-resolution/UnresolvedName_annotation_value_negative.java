//! tests: J06004 annotation-value-names-in-scope
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2f3c0dd8183eee25
// ===== file: lib/Limits.java =====
package lib;

public class Limits {
    public static final int HIGH = 9;
    public static final int LOW = 1;
}
// ===== file: Values.java =====
import static java.lang.annotation.ElementType.FIELD;
import static lib.Limits.*;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import javax.swing.SwingConstants;

@interface Mark {
    int value() default 0;
    ElementType[] targets() default {};
    Shade shade() default Shade.LIGHT;
}

enum Shade { LIGHT, DARK }

interface Base {
    int INHERITED = 2;
}

class Values implements Base, SwingConstants {
    static final int OWN = 1;

    enum Color { RED }

    @interface Tint { Color value(); }

    static class Inner {
        static final int DEEP = 3;
    }

    @Mark(OWN) int own;
    @Mark(INHERITED) int inherited;
    @Mark(CENTER) int fromClassFile;
    @Mark(Integer.MAX_VALUE) int jdkConstant;
    @Mark(targets = FIELD) int staticImport;
    @Mark(HIGH + LOW) int staticImportOnDemand;
    @Mark(targets = ElementType.METHOD) int importedEnum;
    @Mark(targets = java.lang.annotation.ElementType.TYPE) int qualifiedEnum;
    @Tint(Color.RED) int nestedEnumConstant;
    @Mark(Inner.DEEP) int nestedClassConstant;
    @Mark(Values.Inner.DEEP) int qualifiedNestedConstant;
    @Mark(shade = Shade.DARK) int packageEnum;
    @Target(ElementType.TYPE_USE) @interface Use {}

    void body() {
        final int local = 4;
        @Mark(local) int annotatedLocal = 0;
    }

    record Range(@Mark(Range.LIMIT) int low) {
        static final int LIMIT = 5;
    }
}
