//! tests: J07002 static-member-creation
//! tests: J07002 local-inner-superclass
//! tests: J07001 generic-static-inner-type
//! verdict: javac 27.0.1.1 reject h=964150ea16afadbe compiler.err.non-static.cant.be.ref(-,kindname.variable)@8:32 compiler.err.non-static.cant.be.ref(-,kindname.variable)@14:43 compiler.err.encl.class.required@18:9 compiler.err.encl.class.required@21:9 compiler.err.non-static.cant.be.ref(-,kindname.variable)@26:36 compiler.err.non-static.cant.be.ref(-,kindname.class)@37:36 compiler.err.non-static.cant.be.ref(-,kindname.variable)@39:37
class Host {
    class Inner {}
    static class S {
        Object make() { return new Inner(); }
//~^ J07002 static-member-creation
    }
    void f() {
        class Local {
            class Member {}
            static Object make() { return new Member(); }
//~^ J07002 static-member-creation
            Object good() { return new Member(); }
        }
        class Bad extends Local.Member {}
//~^ J07002 local-inner-superclass
        class Sub extends Local {}
        class InheritedBad extends Sub.Member {}
//~^ J07002 local-inner-superclass
    }
    static void g() {
        class Local {
            Object make() { return new Inner(); }
//~^ J07002 static-member-creation
        }
        Object ok = new Host() {
            Object make() { return new Inner(); }
        };
    }
}
class Generic<T> {
    class Inner {}
    static class S {
        Object make() { return new Inner(); }
//~^ J07001 generic-static-inner-type
        Object qualified() { return new Generic.Inner(); }
//~^ J07002 static-member-creation
    }
}
