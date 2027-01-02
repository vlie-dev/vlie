//! verdict: javac 27.0.1.1 reject h=78cc7ae81b4bcc61 compiler.err.method.does.not.override.superclass@8:13 compiler.err.method.does.not.override.superclass@13:13 compiler.err.method.does.not.override.superclass@18:13 compiler.err.method.does.not.override.superclass@23:13 compiler.err.method.does.not.override.superclass@29:13
// Local, anonymous, and enum constant bodies have their own override sets.
class Base { void f() {} }
class Box<T> { void f() {} }
class C {
    void m() {
        class Local extends Base {
            @Override void missing() {}
//~^ J13012 body-class-override
            @Override void f() {}
        }
        Object a = new Base() {
            @Override void missing() {}
//~^ J13012 body-class-override
            @Override void f() {}
        };
        Object b = new Box<>() {
            @Override void missing() {}
//~^ J13012 explicit-anonymous-diamond-override
        };
        record R(int x) {
            @Override public int x() { return x; }
            @Override public void missing() {}
//~^ J13012 body-class-override
        }
    }
    enum E {
        ONE {
            @Override void missing() {}
//~^ J13012 body-class-override
        };
    }
}
