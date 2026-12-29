//! release: 25
//! processors: lombok
//! verdict: javac 25.0.5 reject h=2fdcdd2d6347c3fb compiler.err.override.meth(compiler.misc.cant.override,-)@44:16 compiler.err.override.meth(compiler.misc.cant.override,-)@50:17 compiler.err.override.meth(compiler.misc.cant.override,-)@57:16
// ===== file: q/lombok.config =====
lombok.accessors.makeFinal = true
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter {}
// ===== file: lombok/Setter.java =====
package lombok;
public @interface Setter {}
// ===== file: lombok/experimental/Accessors.java =====
package lombok.experimental;
public @interface Accessors { boolean fluent() default false; boolean chain() default false; boolean makeFinal() default false; String[] prefix() default {}; }
// ===== file: q/C.java =====
package q;

// The configuration makes every accessor final.
@lombok.Getter
public class C {
    int count;
}
// ===== file: p/A.java =====
package p;

import lombok.Getter;
import lombok.Setter;
import lombok.experimental.Accessors;

// @Accessors(makeFinal = true) makes the accessors final, so a subclass
// can't override them.
@Getter
@Setter
@Accessors(makeFinal = true)
class A {
    int size;
}

class B extends A {
    @Override
    public int getSize() {
//~^ J13007 lombok-accessors-make-final
        return 1;
    }

    @Override
    public void setSize(int s) {
//~^ J13007 lombok-accessors-make-final
    }
}

class D extends q.C {
    @Override
    public int getCount() {
//~^ J13007 lombok-accessors-make-final
        return 2;
    }
}
