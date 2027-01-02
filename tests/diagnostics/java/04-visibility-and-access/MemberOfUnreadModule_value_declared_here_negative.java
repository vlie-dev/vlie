//! tests: J04011 member-of-a-value-with-an-erroneous-type
//! verdict: javac 27.0.1.1 reject h=01e95c96688910e5 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@18:5 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@19:5 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@20:5 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@33:9
// ===== file: hid/module-info.java =====
module hid { exports x; }
// ===== file: hid/x/T.java =====
package x;

public class T {
    public void go() {}
    public T next() { return this; }
}
// ===== file: m/module-info.java =====
module m {}
// ===== file: m/p/D.java =====
package p;

public class D {
    x.T field;
    x.T[] array;
    x.T method() { return null; }
}
// ===== file: m/p/C.java =====
package p;

class C extends D {
    void use(D d) {
        // `p.D` names `x.T`, which is the error there and gives these no type.
        d.field.go();
        d.method().next().go();
        for (var element : d.array) {
            element.go();
        }
        x.T own = d.field;
        //~^ J04003 owner-module-not-required-by-qualified-name
        own.go();
    }
}
